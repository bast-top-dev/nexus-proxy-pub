use lazy_static::lazy_static;
use prometheus::{
    register_counter, register_counter_vec, register_gauge, register_gauge_vec, register_histogram_vec,
    Counter, CounterVec, Gauge, GaugeVec, HistogramVec, TextEncoder, Encoder,
};

lazy_static! {
    // Request Metrics
    pub static ref REQUESTS_TOTAL: CounterVec = register_counter_vec!(
        "nexus_proxy_requests_total",
        "Total number of proxy requests",
        &["plan", "status"]
    )
    .unwrap();

    pub static ref REQUEST_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_request_duration_seconds",
        "Request duration in seconds",
        &["plan"],
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0]
    )
    .unwrap();

    pub static ref BYTES_TRANSFERRED: CounterVec = register_counter_vec!(
        "nexus_proxy_bytes_transferred_total",
        "Total bytes transferred",
        &["plan", "direction"]
    )
    .unwrap();

    // Provider Metrics
    pub static ref PROVIDER_HEALTH: GaugeVec = register_gauge_vec!(
        "nexus_proxy_provider_health",
        "Provider health status (1=healthy, 0=unhealthy)",
        &["provider"]
    )
    .unwrap();

    pub static ref PROVIDER_REQUESTS: CounterVec = register_counter_vec!(
        "nexus_proxy_provider_requests_total",
        "Total requests per provider",
        &["provider", "status"]
    )
    .unwrap();

    pub static ref PROVIDER_RESPONSE_TIME: HistogramVec = register_histogram_vec!(
        "nexus_proxy_provider_response_time_seconds",
        "Provider response time in seconds",
        &["provider"],
        vec![0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0]
    )
    .unwrap();

    // User Metrics
    pub static ref TOTAL_USERS: Gauge = register_gauge!(
        "nexus_proxy_total_users",
        "Total number of users"
    )
    .unwrap();

    pub static ref ACTIVE_USERS_24H: Gauge = register_gauge!(
        "nexus_proxy_active_users_24h",
        "Number of active users in last 24 hours"
    )
    .unwrap();

    pub static ref ACTIVE_USERS: Gauge = register_gauge!(
        "nexus_proxy_active_users_total",
        "Number of active users"
    )
    .unwrap();

    pub static ref BLOCKED_USERS: Gauge = register_gauge!(
        "nexus_proxy_blocked_users_total",
        "Number of blocked users"
    )
    .unwrap();

    pub static ref TOTAL_BANDWIDTH_BYTES: Gauge = register_gauge!(
        "nexus_proxy_total_bandwidth_bytes",
        "Total bandwidth used by all users"
    )
    .unwrap();

    pub static ref USER_BANDWIDTH: GaugeVec = register_gauge_vec!(
        "nexus_proxy_user_bandwidth_bytes",
        "Current bandwidth usage per user",
        &["username", "plan"]
    )
    .unwrap();

    // Domain Metrics
    pub static ref DOMAIN_TRAFFIC: GaugeVec = register_gauge_vec!(
        "nexus_proxy_domain_traffic_bytes",
        "Traffic per domain",
        &["domain"]
    )
    .unwrap();

    pub static ref DOMAIN_REQUESTS: GaugeVec = register_gauge_vec!(
        "nexus_proxy_domain_requests_total",
        "Total requests per domain",
        &["domain"]
    )
    .unwrap();

    // Session Metrics
    pub static ref SESSIONS_TOTAL: CounterVec = register_counter_vec!(
        "nexus_proxy_sessions_total",
        "Total number of sessions created",
        &["plan", "type"]
    )
    .unwrap();

    // System Metrics
    pub static ref UPTIME: Gauge = register_gauge!(
        "nexus_proxy_uptime_seconds",
        "Proxy uptime in seconds"
    )
    .unwrap();

    pub static ref CACHE_HITS: CounterVec = register_counter_vec!(
        "nexus_proxy_cache_hits_total",
        "Total cache hits",
        &["cache"]
    )
    .unwrap();

    pub static ref CACHE_MISSES: CounterVec = register_counter_vec!(
        "nexus_proxy_cache_misses_total",
        "Total cache misses",
        &["cache"]
    )
    .unwrap();

    // v3.10.3: Cache lock and cleanup metrics
    pub static ref CACHE_LOCK_WAIT: HistogramVec = register_histogram_vec!(
        "nexus_proxy_cache_lock_wait_seconds",
        "Time spent waiting for cache lock",
        &["type"], // "read" or "write"
        vec![0.00001, 0.0001, 0.0005, 0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0]
    )
    .unwrap();

    pub static ref CACHE_EVICTIONS: Counter = register_counter!(
        "nexus_proxy_cache_ttl_evictions_total",
        "Total cache entries evicted by TTL cleanup"
    )
    .unwrap();

    pub static ref CACHE_SIZE: Gauge = register_gauge!(
        "nexus_proxy_cache_size",
        "Current number of entries in cache"
    )
    .unwrap();

    // Connection Metrics
    pub static ref ACTIVE_CONNECTIONS: Gauge = register_gauge!(
        "nexus_proxy_active_connections",
        "Number of currently active proxy connections"
    )
    .unwrap();

    pub static ref UPSTREAM_ERRORS: CounterVec = register_counter_vec!(
        "nexus_proxy_upstream_errors_total",
        "Total upstream connection errors",
        &["provider", "error_type"]
    )
    .unwrap();

    pub static ref UPSTREAM_CONNECTIONS_OPENED: CounterVec = register_counter_vec!(
        "nexus_proxy_upstream_connections_opened_total",
        "Total upstream connections opened",
        &["provider", "plan"]
    )
    .unwrap();

    pub static ref UPSTREAM_CONNECTIONS_CLOSED: CounterVec = register_counter_vec!(
        "nexus_proxy_upstream_connections_closed_total",
        "Total upstream connections closed",
        &["provider", "plan"]
    )
    .unwrap();

    pub static ref UPSTREAM_CONNECTIONS_ACTIVE: GaugeVec = register_gauge_vec!(
        "nexus_proxy_upstream_connections_active",
        "Active upstream connections",
        &["provider", "plan"]
    )
    .unwrap();

    pub static ref HTTPS_TUNNELS_ACTIVE: GaugeVec = register_gauge_vec!(
        "nexus_proxy_https_tunnels_active",
        "Active HTTPS CONNECT tunnels",
        &["provider", "plan"]
    )
    .unwrap();

    // Database Pool Metrics
    pub static ref DB_POOL_CONNECTIONS_ACTIVE: Gauge = register_gauge!(
        "nexus_proxy_db_pool_connections_active",
        "Number of active database connections currently in use"
    )
    .unwrap();

    pub static ref DB_POOL_CONNECTIONS_IDLE: Gauge = register_gauge!(
        "nexus_proxy_db_pool_connections_idle",
        "Number of idle database connections in the pool"
    )
    .unwrap();

    pub static ref DB_POOL_CONNECTIONS_MAX: Gauge = register_gauge!(
        "nexus_proxy_db_pool_connections_max",
        "Maximum number of database connections allowed in the pool"
    )
    .unwrap();

    pub static ref DB_POOL_WAIT_TIME: HistogramVec = register_histogram_vec!(
        "nexus_proxy_db_pool_wait_time_seconds",
        "Time spent waiting for a database connection from the pool",
        &["operation"],
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0]
    )
    .unwrap();

    pub static ref REDIS_USAGE_BATCH_USER_KEYS: Gauge = register_gauge!(
        "nexus_proxy_redis_usage_batch_user_keys",
        "Number of pending user usage batch keys in Redis"
    )
    .unwrap();

    pub static ref REDIS_USAGE_BATCH_DOMAIN_KEYS: Gauge = register_gauge!(
        "nexus_proxy_redis_usage_batch_domain_keys",
        "Number of pending domain usage batch keys in Redis"
    )
    .unwrap();

    // ========== PERFORMANCE DIAGNOSTICS ==========
    // Request Lifecycle Timing (helps identify bottlenecks)
    
    pub static ref REQUEST_STEP_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_request_step_duration_seconds",
        "Duration of each step in request processing",
        &["step", "plan"],
        vec![0.0001, 0.0005, 0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 20.0]
    )
    .unwrap();

    // Cache Performance (lock contention detection)
    pub static ref CACHE_OPERATION_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_cache_operation_duration_seconds",
        "Duration of cache operations (detects lock contention)",
        &["operation"],
        vec![0.00001, 0.0001, 0.0005, 0.001, 0.005, 0.01, 0.05, 0.1]
    )
    .unwrap();

    // Redis Performance
    pub static ref REDIS_OPERATION_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_redis_operation_duration_seconds",
        "Duration of Redis operations",
        &["operation"],
        vec![0.0001, 0.0005, 0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25]
    )
    .unwrap();

    pub static ref REDIS_CONNECTION_POOL_WAIT: HistogramVec = register_histogram_vec!(
        "nexus_proxy_redis_connection_pool_wait_seconds",
        "Time spent waiting for Redis connection from pool",
        &["operation"],
        vec![0.0001, 0.0005, 0.001, 0.005, 0.01, 0.025, 0.05, 0.1]
    )
    .unwrap();

    // Upstream Connection Performance
    pub static ref UPSTREAM_CONNECT_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_upstream_connect_duration_seconds",
        "Time to establish upstream connection",
        &["provider"],
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0]
    )
    .unwrap();

    // ========== v3.14: SPLIT TIMING FOR BOTTLENECK ANALYSIS ==========
    // These metrics split the total connect time into distinct phases:
    // t0 → t1: Semaphore wait (already tracked as semaphore_wait_duration)
    // t1 → t2: Pre-connect delay (time between semaphore acquired and actual connect() call)
    // t2 → t3: Pure TCP connect (actual network time to establish connection)
    
    pub static ref PRE_CONNECT_DELAY: HistogramVec = register_histogram_vec!(
        "nexus_proxy_pre_connect_delay_seconds",
        "Time between semaphore acquired and actual connect() call (internal overhead)",
        &["provider"],
        vec![0.00001, 0.0001, 0.0005, 0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0]
    )
    .unwrap();

    pub static ref TCP_CONNECT_PURE: HistogramVec = register_histogram_vec!(
        "nexus_proxy_tcp_connect_pure_seconds",
        "Pure TCP connect time (actual network time, excluding all internal waits)",
        &["provider"],
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0]
    )
    .unwrap();

    pub static ref UPSTREAM_CONNECT_RETRIES: CounterVec = register_counter_vec!(
        "nexus_proxy_upstream_connect_retries_total",
        "Number of upstream connection retries",
        &["provider"]
    )
    .unwrap();

    // DB Query Performance
    pub static ref DB_QUERY_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_db_query_duration_seconds",
        "Duration of database queries",
        &["query_type"],
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0]
    )
    .unwrap();

    // Connection Pool Health
    pub static ref DB_POOL_ACQUIRE_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_db_pool_acquire_duration_seconds",
        "Time to acquire DB connection from pool",
        &["operation"],
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0]
    )
    .unwrap();

    pub static ref DB_POOL_ACQUIRE_TIMEOUTS: CounterVec = register_counter_vec!(
        "nexus_proxy_db_pool_acquire_timeouts_total",
        "Number of DB pool acquire timeouts",
        &["operation"]
    )
    .unwrap();

    // Concurrent Request Tracking
    pub static ref CONCURRENT_REQUESTS_BY_PLAN: GaugeVec = register_gauge_vec!(
        "nexus_proxy_concurrent_requests",
        "Number of concurrent requests being processed",
        &["plan"]
    )
    .unwrap();

    pub static ref REQUEST_QUEUE_DEPTH: GaugeVec = register_gauge_vec!(
        "nexus_proxy_request_queue_depth",
        "Depth of request processing queue (indicates backlog)",
        &["plan"]
    )
    .unwrap();

    // Error Rate Tracking (helps identify cascading failures)
    pub static ref ERROR_RATE_5M: GaugeVec = register_gauge_vec!(
        "nexus_proxy_error_rate_5m",
        "Error rate over last 5 minutes (percentage)",
        &["plan"]
    )
    .unwrap();

    // ========== TOKIO RUNTIME METRICS ==========
    pub static ref TOKIO_ACTIVE_TASKS: Gauge = register_gauge!(
        "nexus_proxy_tokio_active_tasks_total",
        "Number of active tasks in Tokio runtime"
    )
    .unwrap();

    pub static ref TOKIO_TASKS_SPAWNED: CounterVec = register_counter_vec!(
        "nexus_proxy_tokio_tasks_spawned_total",
        "Total tasks spawned in Tokio runtime",
        &["task_type"]
    )
    .unwrap();

    pub static ref TOKIO_TASK_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_tokio_task_duration_seconds",
        "Task execution duration in Tokio runtime",
        &["task_type"],
        vec![0.0001, 0.0005, 0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0, 10.0]
    )
    .unwrap();

    pub static ref TOKIO_WORKER_THREADS: Gauge = register_gauge!(
        "nexus_proxy_tokio_worker_threads_total",
        "Number of worker threads in Tokio runtime"
    )
    .unwrap();

    pub static ref TOKIO_BLOCKING_THREADS_ACTIVE: Gauge = register_gauge!(
        "nexus_proxy_tokio_blocking_threads_active",
        "Number of active blocking threads in Tokio runtime"
    )
    .unwrap();

    // ========== NETWORK THROUGHPUT METRICS ==========
    pub static ref NETWORK_BYTES_SENT: CounterVec = register_counter_vec!(
        "nexus_proxy_network_bytes_sent_total",
        "Total bytes sent to upstream providers",
        &["provider"]
    )
    .unwrap();

    pub static ref NETWORK_BANDWIDTH: GaugeVec = register_gauge_vec!(
        "nexus_proxy_network_bandwidth_mbps",
        "Network bandwidth usage in Mbps",
        &["direction"] // upload, download
    )
    .unwrap();

    pub static ref CPU_USAGE_PERCENT: GaugeVec = register_gauge_vec!(
        "nexus_proxy_cpu_usage_percent",
        "CPU usage percentage per core",
        &["core"] // cpu0, cpu1, cpu2, cpu3
    )
    .unwrap();

    pub static ref NETWORK_BYTES_RECEIVED: CounterVec = register_counter_vec!(
        "nexus_proxy_network_bytes_received_total",
        "Total bytes received from upstream providers",
        &["provider"]
    )
    .unwrap();

    pub static ref NETWORK_BANDWIDTH_MBPS: GaugeVec = register_gauge_vec!(
        "nexus_proxy_network_bandwidth_mbps",
        "Current network bandwidth usage in Mbps",
        &["direction"]
    )
    .unwrap();

    pub static ref NETWORK_IO_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_network_io_duration_seconds",
        "Time spent in network I/O operations",
        &["operation"],
        vec![0.0001, 0.0005, 0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0]
    )
    .unwrap();

    // ========== ENHANCED PROVIDER METRICS ==========
    pub static ref PROVIDER_RESPONSE_TIME_BY_COUNTRY: HistogramVec = register_histogram_vec!(
        "nexus_proxy_provider_response_time_by_country_seconds",
        "Provider response time by country and plan",
        &["provider", "country", "plan"],
        vec![0.01, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 20.0]
    )
    .unwrap();

    pub static ref PROVIDER_ERRORS_BY_TYPE: CounterVec = register_counter_vec!(
        "nexus_proxy_provider_errors_by_type_total",
        "Provider errors categorized by type",
        &["provider", "error_type"]
    )
    .unwrap();

    pub static ref PROVIDER_TTFB: HistogramVec = register_histogram_vec!(
        "nexus_proxy_provider_ttfb_seconds",
        "Time to first byte from provider",
        &["provider"],
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0]
    )
    .unwrap();

    pub static ref PROVIDER_ACTIVE_CONNECTIONS: GaugeVec = register_gauge_vec!(
        "nexus_proxy_provider_active_connections_total",
        "Active connections per provider",
        &["provider"]
    )
    .unwrap();

    // ========== REQUEST PIPELINE STAGE METRICS ==========
    pub static ref PIPELINE_STAGE_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_request_pipeline_stage_duration_seconds",
        "Duration of each request pipeline stage",
        &["stage", "plan"],
        vec![0.00001, 0.0001, 0.0005, 0.001, 0.005, 0.01, 0.05, 0.1, 0.5, 1.0, 5.0, 10.0]
    )
    .unwrap();

    pub static ref PIPELINE_STAGE_ACTIVE: GaugeVec = register_gauge_vec!(
        "nexus_proxy_request_pipeline_stage_active",
        "Number of requests currently in each pipeline stage",
        &["stage"]
    )
    .unwrap();

    // NEW: Counter for rate calculation (requests entering each stage per second)
    pub static ref PIPELINE_STAGE_ENTERED: CounterVec = register_counter_vec!(
        "nexus_proxy_pipeline_stage_entered_total",
        "Total requests that entered each pipeline stage (for rate calculation)",
        &["stage"]
    )
    .unwrap();

    // NEW: Completed requests counter (to calculate completion rate)
    pub static ref REQUESTS_COMPLETED: CounterVec = register_counter_vec!(
        "nexus_proxy_requests_completed_total",
        "Total requests that completed (success or error)",
        &["plan", "result"]
    )
    .unwrap();

    // NEW: Stalled writes detection (client backpressure)
    pub static ref STALLED_WRITES: CounterVec = register_counter_vec!(
        "nexus_proxy_stalled_writes_total",
        "Total write operations that stalled (client not reading fast enough)",
        &["plan"]
    )
    .unwrap();

    pub static ref CONNECTIONS_STALLED: GaugeVec = register_gauge_vec!(
        "nexus_proxy_connections_stalled",
        "Number of connections currently stalled waiting for client",
        &["plan"]
    )
    .unwrap();

    // NEW: Transfer phase split timing (upstream read vs downstream write)
    pub static ref TRANSFER_DIRECTION_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_transfer_direction_duration_seconds",
        "Duration of transfer operations split by direction",
        &["direction", "plan"], // direction: "upstream_read" or "downstream_write"
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0]
    )
    .unwrap();

    pub static ref TRANSFER_BYTES_BY_DIRECTION: CounterVec = register_counter_vec!(
        "nexus_proxy_transfer_bytes_by_direction_total",
        "Total bytes transferred by direction",
        &["direction", "plan"] // direction: "upstream_read" or "downstream_write"
    )
    .unwrap();

    // ========== SEMAPHORE / ADMISSION CONTROL METRICS ==========
    pub static ref SEMAPHORE_PERMITS_AVAILABLE: Gauge = register_gauge!(
        "nexus_proxy_semaphore_permits_available",
        "Available permits in the connect semaphore"
    )
    .unwrap();

    // v3.15: NEW - Shows how many permits are actually IN USE (the key metric!)
    pub static ref SEMAPHORE_PERMITS_IN_USE: Gauge = register_gauge!(
        "nexus_proxy_semaphore_permits_in_use",
        "Number of permits currently held (MAX - available)"
    )
    .unwrap();

    // v3.15: NEW - Shows how long a permit is held (not just wait time!)
    pub static ref PERMIT_HOLD_TIME: HistogramVec = register_histogram_vec!(
        "nexus_proxy_permit_hold_time_seconds",
        "How long a permit is held (from acquire to release)",
        &["result"], // "success" or "error"
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0]
    )
    .unwrap();

    pub static ref SEMAPHORE_WAIT_DURATION: HistogramVec = register_histogram_vec!(
        "nexus_proxy_semaphore_wait_duration_seconds",
        "Time spent waiting for semaphore permit",
        &["result"], // "acquired" or "timeout"
        vec![0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0]
    )
    .unwrap();

    pub static ref SEMAPHORE_TIMEOUTS: Counter = register_counter!(
        "nexus_proxy_semaphore_timeouts_total",
        "Total semaphore acquire timeouts (request rejected)"
    )
    .unwrap();

    pub static ref SEMAPHORE_ACQUIRED: Counter = register_counter!(
        "nexus_proxy_semaphore_acquired_total",
        "Total semaphore permits acquired"
    )
    .unwrap();

    // ========== SYSTEM RESOURCE METRICS ==========
    pub static ref MEMORY_USED_BYTES: Gauge = register_gauge!(
        "nexus_proxy_memory_used_bytes",
        "Memory used by nexus-proxy process in bytes"
    )
    .unwrap();

    pub static ref MEMORY_AVAILABLE_BYTES: Gauge = register_gauge!(
        "nexus_proxy_memory_available_bytes",
        "Available system memory in bytes"
    )
    .unwrap();

    pub static ref CONTEXT_SWITCHES: Counter = register_counter!(
        "nexus_proxy_context_switches_total",
        "Total CPU context switches"
    )
    .unwrap();

    pub static ref TCP_CONNECTIONS_BY_STATE: GaugeVec = register_gauge_vec!(
        "nexus_proxy_tcp_connections_by_state",
        "TCP connections by connection state",
        &["state"]
    )
    .unwrap();

    pub static ref OPEN_FDS: Gauge = register_gauge!(
        "nexus_proxy_open_fds_total",
        "Total open file descriptors"
    )
    .unwrap();

    pub static ref FD_LIMIT: Gauge = register_gauge!(
        "nexus_proxy_fd_limit",
        "File descriptor limit"
    )
    .unwrap();

    // ========== v4.0: CONNECT TIMEOUT METRICS ==========
    pub static ref CONNECT_TIMEOUTS: CounterVec = register_counter_vec!(
        "nexus_proxy_connect_timeouts_total",
        "TCP connect timeouts by provider",
        &["provider"]
    )
    .unwrap();

    pub static ref CONNECT_ERRORS: CounterVec = register_counter_vec!(
        "nexus_proxy_connect_errors_total",
        "TCP connect errors by type (timeout, refused, network)",
        &["error_type"]
    )
    .unwrap();

    // ========== v4.0: TCP NETWORK METRICS ==========
    pub static ref TCP_RETRANSMITS: Gauge = register_gauge!(
        "nexus_proxy_tcp_retransmits_total",
        "Total TCP retransmits from /proc/net/netstat"
    )
    .unwrap();

    pub static ref TCP_SYN_SENT: Gauge = register_gauge!(
        "nexus_proxy_tcp_syn_sent",
        "TCP connections in SYN-SENT state"
    )
    .unwrap();

    pub static ref TCP_ESTABLISHED: Gauge = register_gauge!(
        "nexus_proxy_tcp_established",
        "TCP connections in ESTABLISHED state"
    )
    .unwrap();

    pub static ref TCP_TIME_WAIT: Gauge = register_gauge!(
        "nexus_proxy_tcp_time_wait",
        "TCP connections in TIME-WAIT state"
    )
    .unwrap();

    pub static ref TCP_CLOSE_WAIT: Gauge = register_gauge!(
        "nexus_proxy_tcp_close_wait",
        "TCP connections in CLOSE-WAIT state"
    )
    .unwrap();
}

/// Export all metrics in Prometheus format
pub fn export_metrics() -> String {
    let encoder = TextEncoder::new();
    let metric_families = prometheus::gather();
    let mut buffer = Vec::new();
    encoder.encode(&metric_families, &mut buffer).unwrap();
    String::from_utf8(buffer).unwrap()
}

/// Record a successful request
pub fn record_request_success(plan: &str, duration_secs: f64, bytes: u64) {
    REQUESTS_TOTAL.with_label_values(&[plan, "success"]).inc();
    REQUEST_DURATION.with_label_values(&[plan]).observe(duration_secs);
    BYTES_TRANSFERRED
        .with_label_values(&[plan, "out"])
        .inc_by(bytes as f64);
}

/// Record a failed request
pub fn record_request_error(plan: &str, duration_secs: f64) {
    REQUESTS_TOTAL.with_label_values(&[plan, "error"]).inc();
    REQUEST_DURATION.with_label_values(&[plan]).observe(duration_secs);
}

/// Record provider request
pub fn record_provider_request(provider: &str, success: bool, duration_secs: f64) {
    let status = if success { "success" } else { "error" };
    PROVIDER_REQUESTS
        .with_label_values(&[provider, status])
        .inc();
    PROVIDER_RESPONSE_TIME
        .with_label_values(&[provider])
        .observe(duration_secs);
}

/// Update provider health status
pub fn update_provider_health(provider: &str, is_healthy: bool) {
    PROVIDER_HEALTH
        .with_label_values(&[provider])
        .set(if is_healthy { 1.0 } else { 0.0 });
}

/// Record session creation
pub fn record_session_created(plan: &str, is_sticky: bool) {
    let session_type = if is_sticky { "sticky" } else { "rotating" };
    SESSIONS_TOTAL
        .with_label_values(&[plan, session_type])
        .inc();
}

/// Record cache hit/miss
pub fn record_cache_access(cache_name: &str, hit: bool) {
    if hit {
        CACHE_HITS.with_label_values(&[cache_name]).inc();
    } else {
        CACHE_MISSES.with_label_values(&[cache_name]).inc();
    }
}

/// Record cache lock wait time (v3.10.3)
pub fn record_cache_lock_wait(lock_type: &str, duration_secs: f64) {
    CACHE_LOCK_WAIT
        .with_label_values(&[lock_type])
        .observe(duration_secs);
}

/// Record cache TTL evictions (v3.10.3)
pub fn record_cache_evictions(count: usize) {
    CACHE_EVICTIONS.inc_by(count as f64);
}

/// Set current cache size (v3.10.3)
pub fn set_cache_size(size: usize) {
    CACHE_SIZE.set(size as f64);
}

/// Record upstream error
pub fn record_upstream_error(provider: &str, error_type: &str) {
    UPSTREAM_ERRORS
        .with_label_values(&[provider, error_type])
        .inc();
}

pub fn upstream_connection_opened(provider: &str, plan: &str) {
    UPSTREAM_CONNECTIONS_OPENED
        .with_label_values(&[provider, plan])
        .inc();
    UPSTREAM_CONNECTIONS_ACTIVE
        .with_label_values(&[provider, plan])
        .inc();
}

pub fn upstream_connection_closed(provider: &str, plan: &str) {
    UPSTREAM_CONNECTIONS_CLOSED
        .with_label_values(&[provider, plan])
        .inc();
    UPSTREAM_CONNECTIONS_ACTIVE
        .with_label_values(&[provider, plan])
        .dec();
}

pub fn tunnel_started(provider: &str, plan: &str) {
    HTTPS_TUNNELS_ACTIVE
        .with_label_values(&[provider, plan])
        .inc();
}

pub fn tunnel_ended(provider: &str, plan: &str) {
    HTTPS_TUNNELS_ACTIVE
        .with_label_values(&[provider, plan])
        .dec();
}

/// Increment active connections
pub fn connection_started() {
    ACTIVE_CONNECTIONS.inc();
}

/// Decrement active connections
pub fn connection_ended() {
    ACTIVE_CONNECTIONS.dec();
}

// ========== PERFORMANCE DIAGNOSTIC HELPERS ==========

/// Record duration for a specific step in request processing
pub fn record_request_step(step: &str, plan: &str, duration_secs: f64) {
    REQUEST_STEP_DURATION
        .with_label_values(&[step, plan])
        .observe(duration_secs);
}

/// Record cache operation duration
pub fn record_cache_operation(operation: &str, duration_secs: f64) {
    CACHE_OPERATION_DURATION
        .with_label_values(&[operation])
        .observe(duration_secs);
}

/// Record Redis operation duration
pub fn record_redis_operation(operation: &str, duration_secs: f64) {
    REDIS_OPERATION_DURATION
        .with_label_values(&[operation])
        .observe(duration_secs);
}

/// Record Redis connection pool wait time
pub fn record_redis_pool_wait(operation: &str, duration_secs: f64) {
    REDIS_CONNECTION_POOL_WAIT
        .with_label_values(&[operation])
        .observe(duration_secs);
}

/// Record upstream connection duration
pub fn record_upstream_connect(provider: &str, duration_secs: f64, retries: usize) {
    UPSTREAM_CONNECT_DURATION
        .with_label_values(&[provider])
        .observe(duration_secs);
    
    if retries > 0 {
        UPSTREAM_CONNECT_RETRIES
            .with_label_values(&[provider])
            .inc_by(retries as f64);
    }
}

/// Record pre-connect delay (time between semaphore acquired and actual connect())
pub fn record_pre_connect_delay(provider: &str, duration_secs: f64) {
    PRE_CONNECT_DELAY
        .with_label_values(&[provider])
        .observe(duration_secs);
}

/// Record pure TCP connect time (actual network time)
pub fn record_tcp_connect_pure(provider: &str, duration_secs: f64) {
    TCP_CONNECT_PURE
        .with_label_values(&[provider])
        .observe(duration_secs);
}

/// Record DB query duration
pub fn record_db_query(query_type: &str, duration_secs: f64) {
    DB_QUERY_DURATION
        .with_label_values(&[query_type])
        .observe(duration_secs);
}

/// Record DB pool acquire duration
pub fn record_db_pool_acquire(operation: &str, duration_secs: f64) {
    DB_POOL_ACQUIRE_DURATION
        .with_label_values(&[operation])
        .observe(duration_secs);
}

/// Record DB pool acquire timeout
pub fn record_db_pool_timeout(operation: &str) {
    DB_POOL_ACQUIRE_TIMEOUTS
        .with_label_values(&[operation])
        .inc();
}

/// Track concurrent request start
pub fn concurrent_request_started(plan: &str) {
    CONCURRENT_REQUESTS_BY_PLAN
        .with_label_values(&[plan])
        .inc();
}

/// Track concurrent request end
pub fn concurrent_request_ended(plan: &str) {
    CONCURRENT_REQUESTS_BY_PLAN
        .with_label_values(&[plan])
        .dec();
}

// ========== TOKIO RUNTIME HELPERS ==========

/// Record task spawn
pub fn tokio_task_spawned(task_type: &str) {
    TOKIO_TASKS_SPAWNED
        .with_label_values(&[task_type])
        .inc();
    TOKIO_ACTIVE_TASKS.inc();
}

/// Record task completion
pub fn tokio_task_ended(task_type: &str, duration_secs: f64) {
    TOKIO_ACTIVE_TASKS.dec();
    TOKIO_TASK_DURATION
        .with_label_values(&[task_type])
        .observe(duration_secs);
}

/// Set worker thread count
pub fn set_tokio_worker_threads(count: usize) {
    TOKIO_WORKER_THREADS.set(count as f64);
}

/// Update blocking thread count
pub fn set_tokio_blocking_threads(count: usize) {
    TOKIO_BLOCKING_THREADS_ACTIVE.set(count as f64);
}

// ========== NETWORK THROUGHPUT HELPERS ==========

/// Record network bytes sent
pub fn network_bytes_sent(provider: &str, bytes: u64) {
    NETWORK_BYTES_SENT
        .with_label_values(&[provider])
        .inc_by(bytes as f64);
}

/// Record network bytes received
pub fn network_bytes_received(provider: &str, bytes: u64) {
    NETWORK_BYTES_RECEIVED
        .with_label_values(&[provider])
        .inc_by(bytes as f64);
}

/// Update bandwidth gauge
pub fn update_network_bandwidth(direction: &str, mbps: f64) {
    NETWORK_BANDWIDTH_MBPS
        .with_label_values(&[direction])
        .set(mbps);
}

/// Record network I/O duration
pub fn record_network_io(operation: &str, duration_secs: f64) {
    NETWORK_IO_DURATION
        .with_label_values(&[operation])
        .observe(duration_secs);
}

// ========== ENHANCED PROVIDER HELPERS ==========

/// Record provider response with country and plan
pub fn record_provider_response_detailed(
    provider: &str,
    country: &str,
    plan: &str,
    duration_secs: f64,
) {
    PROVIDER_RESPONSE_TIME_BY_COUNTRY
        .with_label_values(&[provider, country, plan])
        .observe(duration_secs);
}

/// Record provider error by type
pub fn record_provider_error_typed(provider: &str, error_type: &str) {
    PROVIDER_ERRORS_BY_TYPE
        .with_label_values(&[provider, error_type])
        .inc();
}

/// Record time to first byte
pub fn record_provider_ttfb(provider: &str, duration_secs: f64) {
    PROVIDER_TTFB
        .with_label_values(&[provider])
        .observe(duration_secs);
}

/// Update active provider connections
pub fn provider_connection_started(provider: &str) {
    PROVIDER_ACTIVE_CONNECTIONS
        .with_label_values(&[provider])
        .inc();
}

pub fn provider_connection_ended(provider: &str) {
    PROVIDER_ACTIVE_CONNECTIONS
        .with_label_values(&[provider])
        .dec();
}

// ========== PIPELINE STAGE HELPERS ==========

/// Record pipeline stage duration
pub fn record_pipeline_stage(stage: &str, plan: &str, duration_secs: f64) {
    PIPELINE_STAGE_DURATION
        .with_label_values(&[stage, plan])
        .observe(duration_secs);
}

/// Track pipeline stage entry (increments both active gauge AND entered counter)
pub fn pipeline_stage_enter(stage: &str) {
    PIPELINE_STAGE_ACTIVE
        .with_label_values(&[stage])
        .inc();
    PIPELINE_STAGE_ENTERED
        .with_label_values(&[stage])
        .inc();
}

/// Track pipeline stage exit
pub fn pipeline_stage_exit(stage: &str) {
    PIPELINE_STAGE_ACTIVE
        .with_label_values(&[stage])
        .dec();
}

/// Record request completion (for completion rate calculation)
pub fn record_request_completed(plan: &str, result: &str) {
    REQUESTS_COMPLETED
        .with_label_values(&[plan, result])
        .inc();
}

/// Record a stalled write (client backpressure detected)
pub fn record_stalled_write(plan: &str) {
    STALLED_WRITES
        .with_label_values(&[plan])
        .inc();
}

/// Track connection stall start
pub fn connection_stall_started(plan: &str) {
    CONNECTIONS_STALLED
        .with_label_values(&[plan])
        .inc();
}

/// Track connection stall end
pub fn connection_stall_ended(plan: &str) {
    CONNECTIONS_STALLED
        .with_label_values(&[plan])
        .dec();
}

/// Record transfer duration by direction (upstream_read or downstream_write)
pub fn record_transfer_direction(direction: &str, plan: &str, duration_secs: f64, bytes: u64) {
    TRANSFER_DIRECTION_DURATION
        .with_label_values(&[direction, plan])
        .observe(duration_secs);
    TRANSFER_BYTES_BY_DIRECTION
        .with_label_values(&[direction, plan])
        .inc_by(bytes as f64);
}

// ========== SEMAPHORE / ADMISSION CONTROL HELPERS ==========

/// Update available semaphore permits and calculate in-use
pub fn update_semaphore_permits(available: usize, max_permits: usize) {
    SEMAPHORE_PERMITS_AVAILABLE.set(available as f64);
    SEMAPHORE_PERMITS_IN_USE.set((max_permits - available) as f64);
}

/// Record semaphore wait time (when acquired)
pub fn record_semaphore_acquired(wait_duration_secs: f64) {
    SEMAPHORE_WAIT_DURATION
        .with_label_values(&["acquired"])
        .observe(wait_duration_secs);
    SEMAPHORE_ACQUIRED.inc();
}

/// Record semaphore timeout
pub fn record_semaphore_timeout(wait_duration_secs: f64) {
    SEMAPHORE_WAIT_DURATION
        .with_label_values(&["timeout"])
        .observe(wait_duration_secs);
    SEMAPHORE_TIMEOUTS.inc();
}

/// Record how long a permit was held (v3.15)
pub fn record_permit_hold_time(hold_duration_secs: f64, success: bool) {
    let result = if success { "success" } else { "error" };
    PERMIT_HOLD_TIME
        .with_label_values(&[result])
        .observe(hold_duration_secs);
}

// ========== SYSTEM RESOURCE HELPERS ==========

/// Update CPU usage
pub fn update_cpu_usage(core: usize, percent: f64) {
    let core_label = format!("cpu{}", core);
    CPU_USAGE_PERCENT
        .with_label_values(&[&core_label])
        .set(percent);
}

/// Update memory usage
pub fn update_memory_usage(used_bytes: u64, available_bytes: u64) {
    MEMORY_USED_BYTES.set(used_bytes as f64);
    MEMORY_AVAILABLE_BYTES.set(available_bytes as f64);
}

/// Increment context switches
pub fn increment_context_switches() {
    CONTEXT_SWITCHES.inc();
}

/// Update TCP connection state counts
pub fn update_tcp_connections(state: &str, count: usize) {
    TCP_CONNECTIONS_BY_STATE
        .with_label_values(&[state])
        .set(count as f64);
}

// ========== v4.0: CONNECT ERROR HELPERS ==========

/// Record a TCP connect timeout
pub fn record_connect_timeout(provider: &str) {
    CONNECT_TIMEOUTS.with_label_values(&[provider]).inc();
    CONNECT_ERRORS.with_label_values(&["timeout"]).inc();
}

/// Record a TCP connect error by type
pub fn record_connect_error(error_type: &str) {
    CONNECT_ERRORS.with_label_values(&[error_type]).inc();
}

// ========== v4.0: TCP NETWORK HELPERS ==========

/// Update TCP socket states (from /proc/net/tcp)
pub fn update_tcp_socket_states(syn_sent: usize, established: usize, time_wait: usize, close_wait: usize) {
    TCP_SYN_SENT.set(syn_sent as f64);
    TCP_ESTABLISHED.set(established as f64);
    TCP_TIME_WAIT.set(time_wait as f64);
    TCP_CLOSE_WAIT.set(close_wait as f64);
}

/// Update TCP retransmit count
pub fn update_tcp_retransmits(count: u64) {
    TCP_RETRANSMITS.set(count as f64);
}

/// Update file descriptor limit
pub fn update_fd_limit(limit: u64) {
    FD_LIMIT.set(limit as f64);
}

/// Update open file descriptor count
pub fn update_open_fds(count: usize) {
    OPEN_FDS.set(count as f64);
}
