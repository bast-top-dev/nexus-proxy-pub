#![recursion_limit = "512"]

use std::{env, sync::Arc, time::Duration};

mod api;
mod cache;
mod cache_manager;
mod config;
mod counting_stream;
mod data;
mod metrics;
mod models;
mod proxy;
mod session_manager;
mod session_utils;
mod text_utils;
mod usage_batcher;

use crate::cache::Cache;
use crate::data::DataManager;

/// Warm up cache by preloading all users with the EXACT keys used by proxy.rs
/// This prevents cold-cache DB stampedes during burst traffic
async fn warmup_user_cache(
    data_manager: &data::PostgreSQLDataManager,
    cache: &cache::MemoryCache,
) -> Result<(), Box<dyn std::error::Error>> {
    log::info!("🔥 Starting user cache warm-up...");
    let start = std::time::Instant::now();
    
    let users = data_manager.get_users().await?;
    let user_count = users.len();
    let mut plan_count = 0;
    
    for user in users {
        // Cache password (for auth check)
        cache
            .set_string(format!("user:{}:password", user.username), user.password.clone())
            .await;
        
        // Cache user ID (for tracking)
        cache
            .set_i64(format!("user:{}:id", user.username), user.id)
            .await;
        
        // Cache traffic multiplier (TMS)
        if let Some(multiplier) = user.traffic_multiplier {
            cache
                .set_string(
                    format!("user:{}:traffic_multiplier", user.username),
                    multiplier.to_string(),
                )
                .await;
        }
        
        // Cache all plan limits
        for plan in &user.plans {
            cache
                .set_i64(
                    format!("user:{}:plan:{}:total", user.username, plan.proxy_id),
                    plan.total,
                )
                .await;
            cache
                .set_i64(
                    format!("user:{}:plan:{}:limit", user.username, plan.proxy_id),
                    plan.limit,
                )
                .await;
            cache
                .set_i64(
                    format!("user:{}:plan:{}:used", user.username, plan.proxy_id),
                    plan.used,
                )
                .await;
            plan_count += 1;
        }
    }
    
    log::info!(
        "✅ Cache warmed up: {} users, {} plans in {:?}",
        user_count,
        plan_count,
        start.elapsed()
    );
    
    Ok(())
}

/// Background task: Update user and domain statistics in Prometheus
async fn update_user_and_domain_stats(
    data_manager: &data::PostgreSQLDataManager,
) -> Result<(), Box<dyn std::error::Error>> {
    let pool = data_manager.get_pool();

    // Update user stats
    let total_users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await?;

    let blocked_users: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE is_blocked = true")
            .fetch_one(pool)
            .await?;

    // Note: domain_usage doesn't have a timestamp, so we can't reliably calculate active users
    // For now, set to 0 (can be enhanced later with a separate tracking table)
    let active_users_24h: i64 = 0;

    // SUM returns NUMERIC, need to cast to BIGINT
    let total_bandwidth: Option<i64> = sqlx::query_scalar("SELECT COALESCE(SUM(used), 0)::BIGINT FROM proxy_plans")
        .fetch_one(pool)
        .await
        .ok();

    metrics::TOTAL_USERS.set(total_users as f64);
    metrics::BLOCKED_USERS.set(blocked_users as f64);
    metrics::ACTIVE_USERS_24H.set(active_users_24h as f64);
    metrics::TOTAL_BANDWIDTH_BYTES.set(total_bandwidth.unwrap_or(0) as f64);

    // Update top 10 domains (cast SUM to BIGINT for type compatibility)
    let top_domains: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT domain, SUM(bytes_used)::BIGINT as total_bytes, SUM(request_count)::BIGINT as total_requests
         FROM domain_usage_daily
         GROUP BY domain
         ORDER BY total_bytes DESC
         LIMIT 10",
    )
    .fetch_all(pool)
    .await?;

    // Reset old domain metrics (clear stale domains)
    // Note: Prometheus will handle this automatically when we update

    for (domain, bytes, requests) in top_domains {
        metrics::DOMAIN_TRAFFIC
            .with_label_values(&[&domain])
            .set(bytes as f64);
        metrics::DOMAIN_REQUESTS
            .with_label_values(&[&domain])
            .set(requests as f64);
    }

    Ok(())
}

/// Background task: Collect system resource metrics
async fn collect_system_metrics() {
    // Previous CPU stats for calculating usage
    let mut prev_cpu_stats: Option<(u64, u64)> = None; // (total_time, idle_time)
    let mut prev_net_stats: Option<(u64, u64)> = None; // (rx_bytes, tx_bytes)
    
    loop {
        // Collect metrics every 5 seconds
        tokio::time::sleep(Duration::from_secs(5)).await;
        
        // === CPU USAGE ===
        if let Ok(stat) = std::fs::read_to_string("/proc/stat") {
            if let Some(cpu_line) = stat.lines().next() {
                // Parse: cpu  user nice system idle iowait irq softirq
                let values: Vec<u64> = cpu_line
                    .split_whitespace()
                    .skip(1)
                    .filter_map(|v| v.parse().ok())
                    .collect();
                
                if values.len() >= 4 {
                    let user = values[0];
                    let nice = values[1];
                    let system = values[2];
                    let idle = values[3];
                    let total = user + nice + system + idle;
                    
                    // Calculate CPU usage since last sample
                    if let Some((prev_total, prev_idle)) = prev_cpu_stats {
                        let total_diff = total.saturating_sub(prev_total);
                        let idle_diff = idle.saturating_sub(prev_idle);
                        
                        if total_diff > 0 {
                            let usage = 100.0 * (1.0 - (idle_diff as f64 / total_diff as f64));
                            // Report as "cpu0" (aggregate)
                            metrics::update_cpu_usage(0, usage);
                        }
                    }
                    
                    prev_cpu_stats = Some((total, idle));
                }
            }
        }
        
        // === NETWORK BANDWIDTH ===
        if let Ok(dev) = std::fs::read_to_string("/proc/net/dev") {
            for line in dev.lines() {
                if line.contains("eth0:") {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 10 {
                        if let (Ok(rx_bytes), Ok(tx_bytes)) = (parts[1].parse::<u64>(), parts[9].parse::<u64>()) {
                            // Calculate bandwidth since last sample (5 seconds)
                            if let Some((prev_rx, prev_tx)) = prev_net_stats {
                                let rx_diff = rx_bytes.saturating_sub(prev_rx);
                                let tx_diff = tx_bytes.saturating_sub(prev_tx);
                                
                                // Convert to Mbps (bytes/sec * 8 / 1,000,000)
                                let rx_mbps = (rx_diff as f64 / 5.0) * 8.0 / 1_000_000.0;
                                let tx_mbps = (tx_diff as f64 / 5.0) * 8.0 / 1_000_000.0;
                                
                                metrics::update_network_bandwidth("download", rx_mbps);
                                metrics::update_network_bandwidth("upload", tx_mbps);
                            }
                            
                            prev_net_stats = Some((rx_bytes, tx_bytes));
                            break;
                        }
                    }
                }
            }
        }
        
        // Get current process info
        if let Ok(pid) = std::process::id().to_string().parse::<i32>() {
            // Read /proc/self/stat for CPU and memory info
            if let Ok(stat) = std::fs::read_to_string("/proc/self/stat") {
                let parts: Vec<&str> = stat.split_whitespace().collect();
                if parts.len() > 23 {
                    // Memory: RSS (resident set size) in pages
                    if let Ok(rss_pages) = parts[23].parse::<u64>() {
                        let page_size = 4096; // Standard page size
                        let memory_used = rss_pages * page_size;
                        
                        // Get available memory from /proc/meminfo
                        if let Ok(meminfo) = std::fs::read_to_string("/proc/meminfo") {
                            for line in meminfo.lines() {
                                if line.starts_with("MemAvailable:") {
                                    if let Some(value) = line.split_whitespace().nth(1) {
                                        if let Ok(available_kb) = value.parse::<u64>() {
                                            let memory_available = available_kb * 1024;
                                            metrics::update_memory_usage(memory_used, memory_available);
                                            break;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            
            // Read /proc/self/status for thread count and context switches
            if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
                for line in status.lines() {
                    if line.starts_with("Threads:") {
                        if let Some(value) = line.split_whitespace().nth(1) {
                            if let Ok(threads) = value.parse::<usize>() {
                                metrics::set_tokio_blocking_threads(threads);
                            }
                        }
                    } else if line.starts_with("voluntary_ctxt_switches:") {
                        if let Some(value) = line.split_whitespace().nth(1) {
                            if let Ok(_switches) = value.parse::<u64>() {
                                // Context switches are cumulative, increment handled by metric
                                metrics::increment_context_switches();
                            }
                        }
                    }
                }
            }
            
            // Read /proc/self/fd to count open file descriptors
            if let Ok(entries) = std::fs::read_dir("/proc/self/fd") {
                let fd_count = entries.count();
                metrics::update_open_fds(fd_count);
            }
            
            // v4.0: Read FD limit from /proc/self/limits
            if let Ok(limits_content) = std::fs::read_to_string("/proc/self/limits") {
                for line in limits_content.lines() {
                    if line.starts_with("Max open files") {
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() >= 5 {
                            if let Ok(soft_limit) = parts[3].parse::<u64>() {
                                metrics::update_fd_limit(soft_limit);
                            }
                        }
                        break;
                    }
                }
            }
            
            // Read /proc/net/tcp and /proc/net/tcp6 for TCP connection states
            let mut tcp_states: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
            
            for tcp_file in &["/proc/net/tcp", "/proc/net/tcp6"] {
                if let Ok(tcp_content) = std::fs::read_to_string(tcp_file) {
                    for (i, line) in tcp_content.lines().enumerate() {
                        if i == 0 { continue; } // Skip header
                        let parts: Vec<&str> = line.split_whitespace().collect();
                        if parts.len() > 3 {
                            // TCP state is in column 4 (hex format)
                            let state_hex = parts[3];
                            let state_name = match state_hex {
                                "01" => "ESTABLISHED",
                                "02" => "SYN_SENT",
                                "03" => "SYN_RECV",
                                "04" => "FIN_WAIT1",
                                "05" => "FIN_WAIT2",
                                "06" => "TIME_WAIT",
                                "07" => "CLOSE",
                                "08" => "CLOSE_WAIT",
                                "09" => "LAST_ACK",
                                "0A" => "LISTEN",
                                "0B" => "CLOSING",
                                _ => "UNKNOWN",
                            };
                            *tcp_states.entry(state_name.to_string()).or_insert(0) += 1;
                        }
                    }
                }
            }
            
            // Update TCP connection state metrics (both generic and specific)
            for (state, count) in &tcp_states {
                metrics::update_tcp_connections(state, *count);
            }
            
            // v4.0: Update specific TCP state gauges for easy monitoring
            let syn_sent = *tcp_states.get("SYN_SENT").unwrap_or(&0);
            let established = *tcp_states.get("ESTABLISHED").unwrap_or(&0);
            let time_wait = *tcp_states.get("TIME_WAIT").unwrap_or(&0);
            let close_wait = *tcp_states.get("CLOSE_WAIT").unwrap_or(&0);
            metrics::update_tcp_socket_states(syn_sent, established, time_wait, close_wait);
            
            // v4.0: Read TCP retransmits from /proc/net/netstat
            if let Ok(netstat_content) = std::fs::read_to_string("/proc/net/netstat") {
                let lines: Vec<&str> = netstat_content.lines().collect();
                for i in 0..lines.len() {
                    if lines[i].starts_with("TcpExt:") && i + 1 < lines.len() {
                        let headers: Vec<&str> = lines[i].split_whitespace().collect();
                        let values: Vec<&str> = lines[i + 1].split_whitespace().collect();
                        
                        // Find TCPRetransFail or TCPLossProbes column
                        for (j, header) in headers.iter().enumerate() {
                            if *header == "TCPRetransFail" || *header == "TCPSynRetrans" {
                                if j < values.len() {
                                    if let Ok(retrans) = values[j].parse::<u64>() {
                                        metrics::update_tcp_retransmits(retrans);
                                    }
                                }
                                break;
                            }
                        }
                        break;
                    }
                }
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let env = env_logger::Env::default().default_filter_or("info");
    env_logger::init_from_env(env);

    // Build custom Tokio runtime with 16 worker threads
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(16)
        .thread_name("nexus-proxy-worker")
        .enable_all()
        .build()?;

    log::info!("🚀 Tokio runtime initialized with 16 worker threads");

    runtime.block_on(async_main())
}

async fn async_main() -> Result<(), Box<dyn std::error::Error>> {

    let config = config::parse_proxy_config_from_file("config.json")?;
    log::info!("Parsed proxy config");

    // Cache TTL: 5 minutes (was 60s - caused cold-cache stampedes after TTL expiry)
    // User data changes are rare, so longer TTL is safe
    let cache = cache::MemoryCache::new(Duration::from_secs(300));
    log::info!("Initialized memory cache");

    let database_url = env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://clemens@localhost/nexus_proxy".to_owned());
    let mut data_manager = data::PostgreSQLDataManager::new(database_url);
    data_manager.connect().await?;
    log::info!("Connected to PostgreSQL");

    // Initialize cache manager and load configuration from database
    let cache_manager = cache_manager::CacheManager::new();
    cache_manager
        .load_from_db(data_manager.get_pool())
        .await?;
    log::info!("Loaded configuration caches from database");

    // WARM UP USER CACHE (prevents DB queries on first connections)
    warmup_user_cache(&data_manager, &cache).await?;

    let config = Arc::new(config);
    let cache = Arc::new(cache);
    let data_manager = Arc::new(data_manager);
    let cache_manager = Arc::new(cache_manager);

    // Initialize session manager (stateless, deterministic routing)
    let session_manager = Arc::new(session_manager::SessionManager::new(cache_manager.clone()));
    log::info!("Initialized session manager (stateless mode)");

    // Initialize usage batcher with Redis (batches DB writes every 40 seconds)
    let redis_url = env::var("REDIS_URL")
        .unwrap_or_else(|_| "redis://127.0.0.1:6379".to_owned());
    let usage_batcher = match usage_batcher::UsageBatcher::new(&redis_url).await {
        Ok(batcher) => {
            let batcher = Arc::new(batcher);
            batcher.clone().start_flush_task(data_manager.clone());
            log::info!("Initialized usage batcher with Redis (40s flush interval, pooled connection)");
            batcher
        }
        Err(e) => {
            log::error!("Failed to connect to Redis: {}. Service will not start.", e);
            return Err(format!("Redis connection failed: {}", e).into());
        }
    };

    // Initialize metrics and start uptime tracker
    // Force initialization of all gauges (lazy_static needs this)
    metrics::TOTAL_USERS.set(0.0);
    metrics::ACTIVE_USERS_24H.set(0.0);
    metrics::BLOCKED_USERS.set(0.0);
    metrics::TOTAL_BANDWIDTH_BYTES.set(0.0);
    metrics::DB_POOL_CONNECTIONS_ACTIVE.set(0.0);
    metrics::DB_POOL_CONNECTIONS_IDLE.set(0.0);
    metrics::DB_POOL_CONNECTIONS_MAX.set(0.0);
    
    // Initialize new advanced monitoring metrics
    metrics::TOKIO_ACTIVE_TASKS.set(0.0);
    metrics::TOKIO_WORKER_THREADS.set(0.0);
    metrics::TOKIO_BLOCKING_THREADS_ACTIVE.set(0.0);
    metrics::MEMORY_USED_BYTES.set(0.0);
    metrics::MEMORY_AVAILABLE_BYTES.set(0.0);
    metrics::OPEN_FDS.set(0.0);
    
    let start_time = std::time::Instant::now();
    tokio::spawn(async move {
        loop {
            metrics::UPTIME.set(start_time.elapsed().as_secs() as f64);
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
    log::info!("Initialized Prometheus metrics");

    // Start background task for DB pool stats updates
    let pool_stats_data_manager = data_manager.clone();
    tokio::spawn(async move {
        log::info!("DB pool stats background task started");
        loop {
            let pool = pool_stats_data_manager.get_pool();
            
            // Get pool statistics
            let pool_size = pool.size() as usize;
            let idle_count = pool.num_idle();
            let active_count = if pool_size > idle_count { pool_size - idle_count } else { 0 };
            
            metrics::DB_POOL_CONNECTIONS_ACTIVE.set(active_count as f64);
            metrics::DB_POOL_CONNECTIONS_IDLE.set(idle_count as f64);
            metrics::DB_POOL_CONNECTIONS_MAX.set(pool.options().get_max_connections() as f64);
            
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });
    log::info!("Started DB pool stats background task (5s interval)");

    // Start background task for system resource metrics collection
    tokio::spawn(async move {
        collect_system_metrics().await;
    });
    log::info!("Started system metrics collector (5s interval)");
    
    // Set Tokio worker thread count metric
    let worker_threads = tokio::runtime::Handle::current().metrics().num_workers();
    metrics::set_tokio_worker_threads(worker_threads);
    log::info!("Tokio runtime initialized with {} worker threads", worker_threads);

    // Start background task for user/domain stats updates
    let stats_data_manager = data_manager.clone();
    tokio::spawn(async move {
        log::info!("Stats background task started");
        loop {
            match update_user_and_domain_stats(&stats_data_manager).await {
                Ok(_) => log::debug!("Stats updated successfully"),
                Err(e) => log::error!("Failed to update user/domain stats: {}", e),
            }
            tokio::time::sleep(Duration::from_secs(10)).await;
        }
    });
    log::info!("Started user/domain stats background task (10s interval)");

    // Note: No cleanup task needed for stateless session manager

    // Start proxy listeners on multiple ports (one per plan)
    // Port 1000 = SOLVE, 2000 = SCALE, 3000 = OPUS, 4000 = MOBILE
    let ports = vec![
        (1000, "SOLVE"),
        (2000, "SCALE"),
        (3000, "OPUS"),
        (4000, "MOBILE"),
    ];

    for (port, plan_name) in ports {
        let mut proxy = proxy::new(
            port,
            config.clone(),
            data_manager.clone(),
            cache.clone(),
            cache_manager.clone(),
            session_manager.clone(),
            usage_batcher.clone(),
        );
        let addr = proxy.bind().await?;
        log::info!("HTTP proxy listening on {} (Plan: {})", addr, plan_name);
        proxy.listen_async();
    }

    let rocket = api::rocket(config, data_manager, cache_manager);
    log::info!("Rocket server starting on port 5000");
    rocket.launch().await?;

    Ok(())
}
