use std::{
    net::SocketAddr,
    sync::{Arc, atomic::Ordering},
};
use rand::{Rng, random};

use base64::{Engine, prelude::BASE64_STANDARD};
use bytes::Bytes;
use http_body_util::{BodyExt, Empty, combinators::BoxBody};
use hyper::{
    Method, Request, Response, StatusCode, Uri, body::Incoming, header::HeaderValue,
    service::service_fn, upgrade::Upgraded,
};
use hyper_util::rt::TokioIo;
use thiserror::Error;
use tokio::{
    io::{self, AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::{Semaphore, OwnedSemaphorePermit},
    task,
    time::{Duration, sleep},
};
use lazy_static::lazy_static;

// v4.4: HANDSHAKE Semaphore - limits the ENTIRE critical path:
// TCP Connect → CONNECT send → TTFB (first byte received)
// 
// CRITICAL FIX: Previously we only limited TCP Connect, then released permit.
// This caused 6500 connections to pile up waiting for TTFB, causing timeout storms.
// Now permit is held until TTFB, limiting concurrent "waiting for response" to MAX_HANDSHAKES.
//
// Recommended: Start with 1000-1500, tune based on upstream_read_timeout rate
const MAX_CONCURRENT_HANDSHAKES: usize = 1000; // Much lower than before! This is the key fix.
const HANDSHAKE_ACQUIRE_TIMEOUT_SECS: u64 = 5; // Shorter timeout - fail fast
const TCP_CONNECT_TIMEOUT_SECS: u64 = 5; // 5s timeout for TCP connect
const UPSTREAM_READ_TIMEOUT_SECS: u64 = 10; // 10s timeout for TTFB

lazy_static! {
    static ref HANDSHAKE_SEMAPHORE: Arc<Semaphore> = {
        log::info!("🔒 Initializing HANDSHAKE semaphore with {} permits (covers TCP+CONNECT+TTFB)", MAX_CONCURRENT_HANDSHAKES);
        Arc::new(Semaphore::new(MAX_CONCURRENT_HANDSHAKES))
    };
}

use crate::{
    cache::{Cache, MemoryCache},
    cache_manager::CacheManager,
    config::ProxyConfig,
    counting_stream,
    data::{DataManager, PostgreSQLDataManager},
    session_manager::SessionManager,
    session_utils::{self, parse_session_from_header},
    usage_batcher::UsageBatcher,
};

/// RAII guard to ensure concurrent_request_ended() is always called
struct ConcurrentRequestGuard {
    plan_id: String,
}

impl ConcurrentRequestGuard {
    fn new(plan_id: &str) -> Self {
        crate::metrics::concurrent_request_started(plan_id);
        ConcurrentRequestGuard {
            plan_id: plan_id.to_string(),
        }
    }
}

impl Drop for ConcurrentRequestGuard {
    fn drop(&mut self) {
        crate::metrics::concurrent_request_ended(&self.plan_id);
    }
}

/// RAII guard for tracking pipeline stages - shows WHERE requests are stuck
struct PipelineStageGuard {
    stage: &'static str,
}

impl PipelineStageGuard {
    fn new(stage: &'static str) -> Self {
        crate::metrics::pipeline_stage_enter(stage);
        PipelineStageGuard { stage }
    }
}

impl Drop for PipelineStageGuard {
    fn drop(&mut self) {
        crate::metrics::pipeline_stage_exit(self.stage);
    }
}

/// RAII guard to track Tokio tasks
struct TokioTaskGuard {
    task_type: String,
    start_time: std::time::Instant,
}

impl TokioTaskGuard {
    fn new(task_type: &str) -> Self {
        crate::metrics::tokio_task_spawned(task_type);
        TokioTaskGuard {
            task_type: task_type.to_string(),
            start_time: std::time::Instant::now(),
        }
    }
}

impl Drop for TokioTaskGuard {
    fn drop(&mut self) {
        crate::metrics::tokio_task_ended(&self.task_type, self.start_time.elapsed().as_secs_f64());
    }
}

type ClientBuilder = hyper::client::conn::http1::Builder;
type ServerBuilder = hyper::server::conn::http1::Builder;

#[derive(Error, Debug)]
pub enum ProxyError {
    #[error("listening without binding to an address is not allowed")]
    NotBoundError,
    #[error("IO error: {0}")]
    IOError(#[from] io::Error),
}

/// Extract domain from URI or CONNECT address
/// Examples:
/// - "https://www.google.com/search" → "www.google.com"
/// - "google.com:443" → "google.com"
/// - "http://amazon.de" → "amazon.de"
fn extract_domain(uri_or_addr: &str) -> String {
    // Try to parse as URI first
    if let Ok(uri) = uri_or_addr.parse::<Uri>() {
        if let Some(host) = uri.host() {
            return host.to_string();
        }
    }
    
    // Fallback: Extract from "host:port" format (CONNECT method)
    if let Some(colon_pos) = uri_or_addr.find(':') {
        return uri_or_addr[..colon_pos].to_string();
    }
    
    // Last resort: return as-is
    uri_or_addr.to_string()
}

pub struct Proxy {
    listener: Option<TcpListener>,
    port: u16, // Specific port for this proxy instance
    proxy_config: Arc<ProxyConfig>,
    data_manager: Arc<PostgreSQLDataManager>,
    cache: Arc<MemoryCache>,
    cache_manager: Arc<CacheManager>,
    session_manager: Arc<SessionManager>,
    usage_batcher: Arc<UsageBatcher>,
}

pub fn new(
    port: u16, // Accept port as parameter
    proxy_config: Arc<ProxyConfig>,
    data_manager: Arc<PostgreSQLDataManager>,
    cache: Arc<MemoryCache>,
    cache_manager: Arc<CacheManager>,
    session_manager: Arc<SessionManager>,
    usage_batcher: Arc<UsageBatcher>,
) -> Proxy {
    Proxy {
        listener: None,
        port,
        proxy_config,
        data_manager,
        cache,
        cache_manager,
        session_manager,
        usage_batcher,
    }
}

impl Proxy {
    pub async fn bind(&mut self) -> io::Result<SocketAddr> {
        let addr = SocketAddr::from(([0, 0, 0, 0], self.port));
        let listener = TcpListener::bind(addr).await?;
        self.listener = Some(listener);
        Ok(addr)
    }

    pub async fn listen(&self) -> Result<(), ProxyError> {
        if self.listener.is_none() {
            return Err(ProxyError::NotBoundError);
        }

        let listener = self.listener.as_ref().unwrap();
        loop {
            let (stream, peer_addr) = listener.accept().await?;
            
            // Get local port from the accepted stream
            let local_port = stream.local_addr().ok().map(|addr| addr.port()).unwrap_or(self.port);
            
            let io = TokioIo::new(stream);

            let proxy_config = self.proxy_config.clone();
            let data_manager = self.data_manager.clone();
            let cache = self.cache.clone();
            let cache_manager = self.cache_manager.clone();
            let session_manager = self.session_manager.clone();
            let usage_batcher = self.usage_batcher.clone();

            tokio::task::spawn(async move {
                if let Err(err) = ServerBuilder::new()
                    .preserve_header_case(true)
                    .title_case_headers(true)
                    .serve_connection(
                        io,
                        service_fn(move |req| {
                            proxy_service(
                                req,
                                proxy_config.clone(),
                                data_manager.clone(),
                                cache.clone(),
                                cache_manager.clone(),
                                session_manager.clone(),
                                usage_batcher.clone(),
                                local_port, // Pass local port to determine plan
                            )
                        }),
                    )
                    .with_upgrades()
                    .await
                {
                    log::error!("Failed to serve connection: {:?}", err);
                }
            });
        }
    }

    pub fn listen_async(self) -> tokio::task::JoinHandle<()> {
        task::spawn(async move {
            if let Err(err) = self.listen().await {
                log::error!("Error in proxy listener: {:?}", err);
            }
        })
    }
}

async fn proxy_service(
    req: Request<Incoming>,
    proxy_config: Arc<ProxyConfig>,
    data_manager: Arc<PostgreSQLDataManager>,
    cache: Arc<MemoryCache>,
    cache_manager: Arc<CacheManager>,
    session_manager: Arc<SessionManager>,
    usage_batcher: Arc<UsageBatcher>,
    local_port: u16, // Port the request came in on
) -> Result<Response<BoxBody<Bytes, hyper::Error>>, hyper::Error> {
    // Track request start time and active connection
    let start_time = std::time::Instant::now();
    let request_id = format!("{:x}", rand::random::<u64>());
    
    // Extract plan_id early for metrics (will be re-extracted later)
    let plan_id_for_metrics = match local_port {
        1000 => "SOLVE",
        2000 => "SCALE",
        3000 => "OPUS",
        4000 => "MOBILE",
        _ => "UNKNOWN",
    };
    
    log::info!("[{}] 🚀 REQUEST START port={} plan={} method={}", request_id, local_port, plan_id_for_metrics, req.method());
    crate::metrics::connection_started();
    
    // Create RAII guard - will automatically decrement on drop
    let _concurrent_guard = ConcurrentRequestGuard::new(plan_id_for_metrics);
    
    // STAGE 1: AUTH
    let _auth_stage = PipelineStageGuard::new("auth");
    let t_auth_start = std::time::Instant::now();
    let proxy_authorization_header_value = req.headers().get("Proxy-Authorization");
    if proxy_authorization_header_value.is_none() {
        log::warn!("[{}] ❌ No Proxy-Authorization header", request_id);
        return Ok(status_code_to_response(
            StatusCode::PROXY_AUTHENTICATION_REQUIRED,
        ));
    }
    let proxy_authorization = proxy_authorization_header_value
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let session = parse_session_from_header(&proxy_authorization);
    if session.is_err() {
        log::warn!("[{}] ❌ Failed to parse session", request_id);
        return Ok(status_code_to_response(
            StatusCode::PROXY_AUTHENTICATION_REQUIRED,
        ));
    }
    let session = session.unwrap();

    if session.username.is_empty() {
        log::warn!("[{}] ❌ Empty username", request_id);
        return Ok(status_code_to_response(
            StatusCode::PROXY_AUTHENTICATION_REQUIRED,
        ));
    }
    let auth_duration = t_auth_start.elapsed().as_secs_f64();
    crate::metrics::record_request_step("auth_parse", plan_id_for_metrics, auth_duration);
    log::debug!("[{}] ✅ Auth parsed: user={} in {:?}", request_id, session.username, t_auth_start.elapsed());
    drop(_auth_stage); // End AUTH stage

    // Extract plan_id from local port (port-based routing)
    // Port 1000 = SOLVE, 2000 = SCALE, 3000 = OPUS, 4000 = MOBILE
    let plan_id = match local_port {
        1000 => {
            log::info!("✅ Detected SOLVE plan from port 1000 for user '{}'", session.username);
            "SOLVE".to_string()
        },
        2000 => {
            log::info!("✅ Detected SCALE plan from port 2000 for user '{}'", session.username);
            "SCALE".to_string()
        },
        3000 => {
            log::info!("✅ Detected OPUS plan from port 3000 for user '{}'", session.username);
            "OPUS".to_string()
        },
        4000 => {
            log::info!("✅ Detected MOBILE plan from port 4000 for user '{}'", session.username);
            "MOBILE".to_string()
        },
        _ => {
            log::warn!(
                "⚠️ Unknown port {} for user '{}', falling back to config plan '{}'",
                local_port,
                session.username,
                proxy_config.id
            );
            proxy_config.id.clone()
        }
    };

    log::debug!(
        "Plan routing for user '{}': Host-based plan_id = '{}'",
        session.username,
        plan_id
    );

    // STAGE 2: CACHE - user lookup and validation
    let _cache_stage = PipelineStageGuard::new("cache");
    let t_cache_start = std::time::Instant::now();
    let user_id = if cache
        .get_string(&format!("user:{}:password", session.username))
        .await
        .is_none()
    {
        let cache_duration = t_cache_start.elapsed().as_secs_f64();
        crate::metrics::record_cache_operation("user_lookup", cache_duration);
        log::info!("[{}] Cache miss for user: {} (checked in {:.3}ms)", request_id, session.username, cache_duration * 1000.0);
        crate::metrics::record_cache_access("user", false);

        // Cache miss, fetch from database
        let t_db_start = std::time::Instant::now();
        let user = match data_manager.get_user(&session.username).await {
            Ok(user) => {
                let db_duration = t_db_start.elapsed().as_secs_f64();
                crate::metrics::record_db_query("get_user", db_duration);
                crate::metrics::record_request_step("db_get_user", plan_id_for_metrics, db_duration);
                log::info!("[{}] User loaded from DB in {:.3}ms", request_id, db_duration * 1000.0);
                user
            },
            Err(err) => {
                log::error!(
                    "[{}] Failed to load user '{}' from database: {}",
                    request_id,
                    session.username,
                    err
                );
                return Ok(status_code_to_response(
                    StatusCode::PROXY_AUTHENTICATION_REQUIRED,
                ));
            }
        };

        // Check if user is blocked
        if user.is_blocked {
            log::warn!("[{}] User '{}' is blocked", request_id, session.username);
            return Ok(status_code_to_response(
                StatusCode::PROXY_AUTHENTICATION_REQUIRED,
            ));
        }

        let user_id = user.id;
        let traffic_multiplier = user.traffic_multiplier.unwrap_or(1.0); // TMS: default 1.0
        
        // Cache traffic multiplier for future requests
        cache
            .set_string(
                format!("user:{}:traffic_multiplier", session.username),
                traffic_multiplier.to_string(),
            )
            .await;

        // Cache the user for future requests
        cache
            .set_string(format!("user:{}:password", session.username), user.password)
            .await;
        cache
            .set_i64(format!("user:{}:id", session.username), user_id)
            .await;
        for plan in user.plans {
            cache
                .set_i64(
                    format!("user:{}:plan:{}:total", session.username, plan.proxy_id),
                    plan.total,
                )
                .await;
            cache
                .set_i64(
                    format!("user:{}:plan:{}:limit", session.username, plan.proxy_id),
                    plan.limit,
                )
                .await;
            cache
                .set_i64(
                    format!("user:{}:plan:{}:used", session.username, plan.proxy_id),
                    plan.used,
                )
                .await;
        }

        user_id
    } else {
        // User in cache, get ID from cache
        let cache_duration = t_cache_start.elapsed().as_secs_f64();
        crate::metrics::record_cache_operation("user_lookup_hit", cache_duration);
        crate::metrics::record_request_step("cache_hit", plan_id_for_metrics, cache_duration);
        log::debug!("[{}] Cache HIT for user {} in {:.3}ms", request_id, session.username, cache_duration * 1000.0);
        
        match cache
            .get_i64(&format!("user:{}:id", session.username))
            .await
        {
            Some(id) => id,
            None => {
                // ID not cached yet (shouldn't happen, but fallback to DB)
                match data_manager.get_user(&session.username).await {
                    Ok(user) => {
                        cache
                            .set_i64(format!("user:{}:id", session.username), user.id)
                            .await;
                        user.id
                    }
                    Err(_) => {
                        return Ok(status_code_to_response(
                            StatusCode::PROXY_AUTHENTICATION_REQUIRED,
                        ));
                    }
                }
            }
        }
    };

    // Get traffic multiplier from cache (TMS)
    let traffic_multiplier = match cache
        .get_string(&format!("user:{}:traffic_multiplier", session.username))
        .await
    {
        Some(m) => m.parse::<f64>().unwrap_or(1.0),
        None => 1.0, // Default if not cached
    };

    // TIMING: Cache lookups (password, limit, total, used)
    let t_cache_lookups = std::time::Instant::now();

    // Get user session from cache or database
    let cached_password = match cache
        .get_string(&format!("user:{}:password", session.username))
        .await
    {
        Some(password) => {
            crate::metrics::record_cache_access("user", true);
            password
        }
        None => {
            log::error!(
                "Password cache missing for user '{}' after warmup",
                session.username
            );
            return Ok(status_code_to_response(
                StatusCode::PROXY_AUTHENTICATION_REQUIRED,
            ));
        }
    };
    let cached_limit = match cache
        .get_i64(&format!(
            "user:{}:plan:{}:limit",
            session.username, plan_id
        ))
        .await
    {
        Some(limit) => limit,
        None => {
            log::error!(
                "Limit cache missing for user '{}' plan '{}'",
                session.username,
                plan_id
            );
            return Ok(status_code_to_response(
                StatusCode::PROXY_AUTHENTICATION_REQUIRED,
            ));
        }
    };
    let cached_total = match cache
        .get_i64(&format!(
            "user:{}:plan:{}:total",
            session.username, plan_id
        ))
        .await
    {
        Some(total) => total,
        None => {
            log::error!(
                "Total cache missing for user '{}' plan '{}'",
                session.username,
                plan_id
            );
            return Ok(status_code_to_response(
                StatusCode::PROXY_AUTHENTICATION_REQUIRED,
            ));
        }
    };
    let cached_used = match cache
        .get_i64(&format!(
            "user:{}:plan:{}:used",
            session.username, plan_id
        ))
        .await
    {
        Some(used) => used,
        None => {
            log::error!(
                "Used cache missing for user '{}' plan '{}'",
                session.username,
                plan_id
            );
            return Ok(status_code_to_response(
                StatusCode::PROXY_AUTHENTICATION_REQUIRED,
            ));
        }
    };
    
    let cache_lookups_duration = t_cache_lookups.elapsed().as_secs_f64();
    crate::metrics::record_request_step("cache_lookups", plan_id_for_metrics, cache_lookups_duration);
    log::debug!("[{}] ✅ Cache lookups completed in {:.3}ms", request_id, cache_lookups_duration * 1000.0);
    drop(_cache_stage); // End CACHE stage

    // If the user has limits, use it else total
    let limit = if cached_limit == -1 {
        cached_total
    } else {
        cached_limit
    };

    // Check if the user has exceeded their plan limits
    if cached_used >= limit {
        log::warn!(
            "User '{}' exceeded limit: used {} bytes (limit {})",
            session.username,
            cached_used,
            limit
        );
        return Ok(status_code_to_response(
            StatusCode::PROXY_AUTHENTICATION_REQUIRED,
        ));
    }
    // Check if the password matches the cached password
    if cached_password != session.password {
        log::warn!("Password mismatch for user '{}'", session.username);
        return Ok(status_code_to_response(
            StatusCode::PROXY_AUTHENTICATION_REQUIRED,
        ));
    }

    // Normalize country code for provider lookup (UK → GB for consistency)
    // Most providers use ISO standard GB, except NetNut which uses UK
    let normalized_country = session_utils::normalize_country_code(&session.country_code);
    
    // STAGE 3: SESSION - session manager lookup
    let _session_stage = PipelineStageGuard::new("session");
    let t_session_start = std::time::Instant::now();
    
    // Use SessionManager to get or create session (handles sticky sessions and TTL)
    // Returns ALL provider data to avoid redundant lookups
    let (provider_id, upstream_addr, username_template, password_template, upstream_session_id, resolved_country) = match session_manager
        .get_or_create_session(
            user_id,
            &session.username,
            &plan_id,
            &normalized_country,
            session.session_id.as_deref(),
        )
        .await
    {
        Ok(s) => s,
        Err(e) => {
            log::error!(
                "Failed to get/create session for user '{}': {}",
                session.username,
                e
            );
            return Ok(status_code_to_response(
                StatusCode::PROXY_AUTHENTICATION_REQUIRED,
            ));
        }
    };
    
    let session_duration = t_session_start.elapsed().as_secs_f64();
    crate::metrics::record_request_step("session_manager", plan_id_for_metrics, session_duration);
    log::debug!("[{}] Session manager completed in {:.3}ms", request_id, session_duration * 1000.0);
    drop(_session_stage); // End SESSION stage
    
    // Map country code to provider-specific format
    // NetNut: GB → UK (they use "UK" instead of ISO standard)
    // All others: Keep GB (ISO standard)
    let provider_country = session_utils::map_country_code_for_provider(&resolved_country, &provider_id);

    // Format upstream credentials using templates
    // The SessionManager already formatted the session ID correctly for the provider
    // For NetNut: Use -sid-XXX (nnid doesn't work)
    // For Bright Data: Use -session-XXX (automatically 24h sticky, TTL not configurable)
    // For FlashProxy: Use -time-TTL-session-XXX (TTL in minutes)
    // For IPRoyal: alphanumeric session ID in password
    // For rotating: empty string
    let session_part = if session.session_id.is_some() {
        // Sticky session: Format depends on provider
        match provider_id.as_str() {
            "netnut" => format!("-sid-{}", upstream_session_id),
            "brightdata" => {
                // Bright Data: -session-XXX (fixed 24h TTL, session_time parameter not supported)
                format!("-session-{}", upstream_session_id)
            },
            "flashproxy" => {
                // FlashProxy: -time-TTL-session-XXX
                let ttl_minutes = session.ttl.unwrap_or(30); // Default 30 minutes
                format!("-time-{}-session-{}", ttl_minutes, upstream_session_id)
            },
            _ => format!("-session-{}", upstream_session_id), // Default to -session-
        }
    } else {
        // Rotating: No session part
        String::new()
    };
    
    let upstream_username = username_template
        .replace("{COUNTRY}", &provider_country)
        .replace("{SESSION}", &session_part);
    
    // Convert user TTL to provider format (minutes → "lifetime-Xm")
    let lifetime_str = if let Some(ttl_minutes) = session.ttl {
        format!("{}m", ttl_minutes)
    } else {
        // No user TTL specified, use plan default or provider default
        "30m".to_string() // Default 30 minutes
    };
    
    let upstream_password = password_template
        .replace("{COUNTRY}", &provider_country)
        .replace("{SESSION}", &upstream_session_id)
        .replace("{LIFETIME}", &lifetime_str);

    // Create the authorization header for the upstream proxy
    let authorization_value = HeaderValue::from_str(&format!(
        "Basic {}",
        BASE64_STANDARD.encode(format!("{}:{}", upstream_username, upstream_password))
    ))
    .unwrap(); // Guaranteed to be valid UTF-8 since it's base64 encoded

    log::info!(
        "Proxying request for user '{}' from country '{}' (resolved: '{}', provider_format: '{}') to provider '{}' ({}) | upstream_user='{}' upstream_pass='{}' session_id='{}'",
        &session.username,
        &session.country_code,
        &resolved_country,
        &provider_country,
        &provider_id,
        &upstream_addr,
        &upstream_username,
        &upstream_password,
        session.session_id.as_deref().unwrap_or("ROTATING")
    );

    // STAGE 4: CONNECT - v4.4: Handshake semaphore now covers TCP Connect + TTFB
    // Permit is held until first byte received from upstream!
    let t_upstream_start = std::time::Instant::now();
    log::info!("[{}] 🔌 Connecting to upstream: {} ({})", request_id, provider_id, upstream_addr);
    let (upstream, retries, timings, handshake_permit) = match connect_with_handshake_permit(&upstream_addr, &provider_id).await {
        Ok((stream, retry_count, timings, permit)) => {
            let connect_duration = t_upstream_start.elapsed().as_secs_f64();
            crate::metrics::record_upstream_connect(&provider_id, connect_duration, retry_count);
            crate::metrics::record_request_step("upstream_connect", &plan_id, connect_duration);
            
            log::info!(
                "[{}] ✅ TCP connected in {:.0}ms | sem_wait={:.0}ms tcp_pure={:.0}ms | retries={} | permit HELD for TTFB",
                request_id,
                connect_duration * 1000.0,
                timings.semaphore_wait_secs * 1000.0,
                timings.tcp_connect_pure_secs * 1000.0,
                retry_count
            );
            (stream, retry_count, timings, permit)
        },
        Err(err) => {
            let connect_duration = t_upstream_start.elapsed().as_secs_f64();
            crate::metrics::record_request_step("upstream_connect_failed", &plan_id, connect_duration);
            log::error!(
                "[{}] ❌ Upstream connect FAILED after {:.3}ms: provider='{}' addr='{}' err={}",
                request_id,
                connect_duration * 1000.0,
                provider_id,
                upstream_addr,
                err
            );
            let duration = start_time.elapsed().as_secs_f64();
            crate::metrics::connection_ended();
            crate::metrics::record_request_error(&plan_id, duration);
            crate::metrics::record_upstream_error(&provider_id, "connect_failed");
            crate::metrics::record_request_completed(&plan_id, "error");
            return Ok(status_code_to_response(StatusCode::BAD_GATEWAY));
        }
    };
    crate::metrics::upstream_connection_opened(&provider_id, &plan_id);

    // STAGE 5: TRANSFER - data transfer (HTTP request/response or HTTPS tunnel)
    let _transfer_stage = PipelineStageGuard::new("transfer");

    // Handle CONNECT method for HTTPS tunneling or other methods for HTTP requests
    let result = if Method::CONNECT == req.method() {
        log::info!("[{}] 🔐 HTTPS CONNECT tunnel", request_id);
        drop(_transfer_stage); // HTTPS tunnel handles its own transfer stage
        
        // For HTTPS tunnels, we DON'T decrement concurrent_request here
        // because the tunnel runs in background and will decrement when done
        // v4.4: Pass handshake_permit to tunnel - will be released after TTFB
        let response = proxy_service_https(
            req,
            upstream,
            session.username,
            authorization_value,
            provider_id.clone(),
            plan_id.clone(),
            traffic_multiplier, // TMS
            data_manager,
            cache,
            usage_batcher,
            request_id.clone(),
            handshake_permit, // v4.4: Permit held until TTFB
        )
        .await;
        
        // Return early for HTTPS - metrics will be handled in the tunnel
        return response
    } else {
        log::info!("[{}] 📄 HTTP request", request_id);
        // v4.4: For HTTP, release permit immediately (no CONNECT handshake with upstream)
        drop(handshake_permit);
        crate::metrics::update_semaphore_permits(HANDSHAKE_SEMAPHORE.available_permits(), MAX_CONCURRENT_HANDSHAKES);
        
        proxy_service_http(
            req,
            upstream,
            session.username,
            authorization_value,
            provider_id.clone(),
            plan_id.clone(),
            traffic_multiplier, // TMS
            data_manager,
            cache,
            usage_batcher,
            request_id.clone(),
        )
        .await
    };

    // Track metrics and cleanup
    let duration = start_time.elapsed().as_secs_f64();
    crate::metrics::connection_ended();
    crate::metrics::record_request_step("total_request", &plan_id, duration);
    
    match &result {
        Ok(response) if response.status().is_success() => {
            log::info!("[{}] ✅ REQUEST COMPLETE in {:.3}s status={}", request_id, duration, response.status());
            crate::metrics::record_request_success(&plan_id, duration, 0);
            crate::metrics::record_request_completed(&plan_id, "success");
            crate::metrics::record_session_created(&plan_id, session.session_id.is_some());
        }
        Ok(response) => {
            log::warn!("[{}] ⚠️  REQUEST FAILED in {:.3}s status={}", request_id, duration, response.status());
            crate::metrics::record_request_error(&plan_id, duration);
            crate::metrics::record_request_completed(&plan_id, "error");
        }
        Err(e) => {
            log::error!("[{}] ❌ REQUEST ERROR in {:.3}s: {:?}", request_id, duration, e);
            crate::metrics::record_request_error(&plan_id, duration);
            crate::metrics::record_request_completed(&plan_id, "error");
        }
    }

    result
}

async fn proxy_service_https(
    req: Request<Incoming>,
    upstream: TcpStream,
    username: String,
    authorization_value: HeaderValue,
    provider_id: String,
    proxy_id: String,
    traffic_multiplier: f64, // TMS
    data_manager: Arc<PostgreSQLDataManager>,
    cache: Arc<MemoryCache>,
    usage_batcher: Arc<UsageBatcher>,
    request_id: String,
    handshake_permit: OwnedSemaphorePermit, // v4.4: Permit held until TTFB
) -> Result<Response<BoxBody<Bytes, hyper::Error>>, hyper::Error> {
    if let Some(addr) = host_addr(req.uri()) {
        tokio::task::spawn(async move {
            let _task_guard = TokioTaskGuard::new("https_tunnel");
            let _transfer_stage = PipelineStageGuard::new("transfer"); // HTTPS tunnel transfer
            
            match hyper::upgrade::on(req).await {
                Ok(upgraded) => {
                    if let Err(e) = proxy_https_tunnel(
                        upgraded,
                        upstream,
                        addr,
                        username,
                        authorization_value,
                        provider_id.clone(),
                        proxy_id,
                        traffic_multiplier, // TMS
                        data_manager,
                        cache,
                        usage_batcher,
                        request_id.clone(),
                        handshake_permit, // v4.4: Pass permit to tunnel
                    )
                    .await
                    {
                        log::error!("[{}] ❌ HTTPS tunnel error: {}", request_id, e);
                    };
                }
                Err(e) => {
                    log::error!("[{}] Upgrade error: {}", request_id, e);
                    // v4.4: Release permit on upgrade error
                    drop(handshake_permit);
                    crate::metrics::update_semaphore_permits(HANDSHAKE_SEMAPHORE.available_permits(), MAX_CONCURRENT_HANDSHAKES);
                    crate::metrics::upstream_connection_closed(&provider_id, &proxy_id);
                }
            }
        });

        Ok(Response::new(empty()))
    } else {
        // v4.4: Release permit on bad request
        drop(handshake_permit);
        crate::metrics::update_semaphore_permits(HANDSHAKE_SEMAPHORE.available_permits(), MAX_CONCURRENT_HANDSHAKES);
        crate::metrics::upstream_connection_closed(&provider_id, &proxy_id);
        Ok(status_code_to_response(StatusCode::BAD_REQUEST))
    }
}

async fn proxy_https_tunnel(
    upgraded: Upgraded,
    mut upstream: TcpStream,
    addr: String,
    username: String,
    authorization_value: HeaderValue,
    provider_id: String,
    proxy_id: String,
    traffic_multiplier: f64, // TMS
    data_manager: Arc<PostgreSQLDataManager>,
    cache: Arc<MemoryCache>,
    usage_batcher: Arc<UsageBatcher>,
    request_id: String,
    handshake_permit: OwnedSemaphorePermit, // v4.4: Permit held until TTFB
) -> std::io::Result<()> {
    let t_tunnel_start = std::time::Instant::now();
    let mut upgraded = TokioIo::new(upgraded);

    // Send CONNECT request to upstream proxy
    let t_connect_send = std::time::Instant::now();
    let connect_str = format!(
        "CONNECT {} HTTP/1.1\r\nHost: {}\r\nProxy-Authorization: {}\r\n\r\n",
        addr,
        addr,
        authorization_value.to_str().unwrap(),
    );
    log::info!("[{}] 📡 Sending CONNECT to upstream: {}", request_id, addr);

    if let Err(err) = upstream.write_all(connect_str.as_bytes()).await {
        log::error!("[{}] ❌ CONNECT write failed after {:?}: {}", request_id, t_connect_send.elapsed(), err);
        // v4.4: Release permit on error
        drop(handshake_permit);
        crate::metrics::update_semaphore_permits(HANDSHAKE_SEMAPHORE.available_permits(), MAX_CONCURRENT_HANDSHAKES);
        crate::metrics::upstream_connection_closed(&provider_id, &proxy_id);
        return Err(err);
    }

    // Read the response from the upstream proxy and check if it was successful
    // v4.2: Add TTFB (Time to First Byte) measurement - this is what testers call "response time"
    // v4.4: Permit is released AFTER receiving first byte (TTFB)
    let t_connect_resp = std::time::Instant::now();
    let mut buf = [0u8; 4096];
    
    // Add timeout for upstream read to categorize errors properly
    let read_result = tokio::time::timeout(
        Duration::from_secs(UPSTREAM_READ_TIMEOUT_SECS),
        upstream.read(&mut buf)
    ).await;
    
    let n = match read_result {
        Ok(Ok(0)) => {
            // Connection closed without response = reset
            let ttfb = t_connect_resp.elapsed().as_secs_f64();
            log::error!("[{}] ❌ CONNECT upstream closed connection (reset) after {:.0}ms", request_id, ttfb * 1000.0);
            crate::metrics::record_provider_error_typed(&provider_id, "upstream_reset");
            // v4.4: Release permit on error
            drop(handshake_permit);
            crate::metrics::update_semaphore_permits(HANDSHAKE_SEMAPHORE.available_permits(), MAX_CONCURRENT_HANDSHAKES);
            crate::metrics::upstream_connection_closed(&provider_id, &proxy_id);
            return Err(std::io::Error::new(std::io::ErrorKind::ConnectionReset, "Upstream closed connection"));
        },
        Ok(Ok(n)) => {
            // SUCCESS: Record TTFB - this is THE metric that matters!
            let ttfb = t_connect_resp.elapsed().as_secs_f64();
            crate::metrics::record_provider_ttfb(&provider_id, ttfb);
            
            // v4.4: CRITICAL - Release handshake permit NOW that we have first byte!
            // This is the key fix: permit covers TCP Connect → CONNECT send → TTFB
            let permit_hold_time = t_tunnel_start.elapsed().as_secs_f64();
            crate::metrics::record_permit_hold_time(permit_hold_time, true);
            drop(handshake_permit);
            crate::metrics::update_semaphore_permits(HANDSHAKE_SEMAPHORE.available_permits(), MAX_CONCURRENT_HANDSHAKES);
            log::debug!("[{}] ✅ CONNECT response: TTFB={:.0}ms, permit released after {:.0}ms ({} bytes)", 
                request_id, ttfb * 1000.0, permit_hold_time * 1000.0, n);
            n
        },
        Ok(Err(err)) => {
            // Read error (not timeout)
            let ttfb = t_connect_resp.elapsed().as_secs_f64();
            let error_type = if err.kind() == std::io::ErrorKind::ConnectionReset {
                "upstream_reset"
            } else {
                "upstream_read_error"
            };
            log::error!("[{}] ❌ CONNECT read failed after {:.0}ms: {} (type={})", request_id, ttfb * 1000.0, err, error_type);
            crate::metrics::record_provider_error_typed(&provider_id, error_type);
            // v4.4: Release permit on error
            drop(handshake_permit);
            crate::metrics::update_semaphore_permits(HANDSHAKE_SEMAPHORE.available_permits(), MAX_CONCURRENT_HANDSHAKES);
            crate::metrics::upstream_connection_closed(&provider_id, &proxy_id);
            return Err(err);
        },
        Err(_timeout) => {
            // Timeout waiting for upstream response
            let ttfb = t_connect_resp.elapsed().as_secs_f64();
            log::error!("[{}] ❌ CONNECT upstream timeout after {:.0}ms (no response from IPRoyal)", request_id, ttfb * 1000.0);
            crate::metrics::record_provider_error_typed(&provider_id, "upstream_read_timeout");
            // v4.4: Release permit on timeout
            drop(handshake_permit);
            crate::metrics::update_semaphore_permits(HANDSHAKE_SEMAPHORE.available_permits(), MAX_CONCURRENT_HANDSHAKES);
            crate::metrics::upstream_connection_closed(&provider_id, &proxy_id);
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "Upstream read timeout"));
        }
    };
    
    let resp_str = String::from_utf8_lossy(&buf[..n]);
    if !resp_str.starts_with("HTTP/1.1 200") {
        // Upstream returned an error (407 auth fail, 503 overload, etc.)
        let status_code = resp_str.split_whitespace().nth(1).unwrap_or("unknown");
        let error_type = match status_code {
            "407" => "upstream_auth_failed",
            "503" => "upstream_overloaded",
            "502" => "upstream_bad_gateway",
            _ => "upstream_error_response"
        };
        log::error!("[{}] ❌ CONNECT failed: upstream returned {} (type={})", request_id, resp_str.lines().next().unwrap_or("(empty)"), error_type);
        crate::metrics::record_provider_error_typed(&provider_id, error_type);
        crate::metrics::upstream_connection_closed(&provider_id, &proxy_id);
        return Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            format!("Failed to establish tunnel: {}", resp_str),
        ));
    }
    log::info!("[{}] ✅ Tunnel established to {} in {:?}", request_id, addr, t_tunnel_start.elapsed());

    // Start bidirectional copy to and from the upgraded connection and the server
    let t_copy_start = std::time::Instant::now();
    crate::metrics::tunnel_started(&provider_id, &proxy_id);
    let copy_result = tokio::io::copy_bidirectional(&mut upgraded, &mut upstream).await;
    let copy_duration = t_copy_start.elapsed();
    crate::metrics::tunnel_ended(&provider_id, &proxy_id);
    crate::metrics::upstream_connection_closed(&provider_id, &proxy_id);
    
    let (from_client, from_server) = match copy_result {
        Ok((client_bytes, server_bytes)) => {
            // Record transfer metrics by direction
            let duration_secs = copy_duration.as_secs_f64();
            // client→server = upstream_write (we send to upstream)
            // server→client = downstream_write (we send to client)
            crate::metrics::record_transfer_direction("upstream_write", &proxy_id, duration_secs, client_bytes);
            crate::metrics::record_transfer_direction("downstream_write", &proxy_id, duration_secs, server_bytes);
            crate::metrics::record_request_completed(&proxy_id, "success");
            (client_bytes, server_bytes)
        },
        Err(e) => {
            crate::metrics::record_request_completed(&proxy_id, "error");
            return Err(e);
        }
    };
    log::info!("[{}] 🏁 Tunnel completed: client→server={} server→client={} duration={:?}", request_id, from_client, from_server, copy_duration);
    let bytes_used = (from_client + from_server + n as u64 + connect_str.len() as u64) as i64;
    
    log::info!(
        "HTTPS Tunnel '{}' → from_client={}, from_server={}, connect_overhead={}, total={}",
        addr, from_client, from_server, n as u64 + connect_str.len() as u64, bytes_used
    );

    // Extract domain for tracking
    let domain = extract_domain(&addr);

    // Apply TMS (Traffic Multiplier System)
    let charged_bytes = (bytes_used as f64 * traffic_multiplier) as i64;
    
    // Record bandwidth metrics (before async spawn)
    crate::metrics::BYTES_TRANSFERRED
        .with_label_values(&[&proxy_id, "total"])
        .inc_by(charged_bytes as f64);

    // Update the user's usage in cache and batch to database (every 40s)
    tokio::task::spawn(async move {
        cache
            .increment_i64(
                &format!("user:{}:plan:{}:used", &username, &proxy_id),
                charged_bytes,
            )
            .await;
        
        // Add to usage batcher (will be flushed to DB every 40s)
        usage_batcher
            .add_user_usage(username.clone(), proxy_id.clone(), charged_bytes)
            .await;
        usage_batcher
            .add_domain_usage(username, proxy_id, domain, charged_bytes)
            .await;
    });
    Ok(())
}

async fn proxy_service_http(
    mut req: Request<Incoming>,
    upstream: TcpStream,
    username: String,
    authorization_value: HeaderValue,
    provider_id: String,
    proxy_id: String,
    traffic_multiplier: f64, // TMS
    data_manager: Arc<PostgreSQLDataManager>,
    cache: Arc<MemoryCache>,
    usage_batcher: Arc<UsageBatcher>,
    request_id: String,
) -> Result<Response<BoxBody<Bytes, hyper::Error>>, hyper::Error> {
    // Extract domain before we move req
    let domain = extract_domain(&req.uri().to_string());
    log::info!("[{}] 📄 HTTP request to: {}", request_id, domain);
    
    // Add proxy headers to existing request
    let t_http_start = std::time::Instant::now();
    req.headers_mut()
        .insert("Proxy-Authorization", authorization_value);

    // Do the proxy request
    let (counting_stream, bytes_written) = counting_stream::new(upstream);
    let io = TokioIo::new(counting_stream);

    // TIMING: Hyper HTTP handshake
    let t_handshake_start = std::time::Instant::now();
    let (mut sender, conn) = match ClientBuilder::new()
        .preserve_header_case(true)
        .title_case_headers(true)
        .handshake(io)
        .await
    {
        Ok(result) => {
            let handshake_duration = t_handshake_start.elapsed().as_secs_f64();
            crate::metrics::record_request_step("hyper_handshake", &proxy_id, handshake_duration);
            log::debug!("[{}] ✅ Hyper handshake completed in {:.3}ms", request_id, handshake_duration * 1000.0);
            result
        },
        Err(err) => {
            let handshake_duration = t_handshake_start.elapsed().as_secs_f64();
            crate::metrics::record_request_step("hyper_handshake_failed", &proxy_id, handshake_duration);
            log::error!("[{}] ❌ HTTP handshake failed after {:.3}ms: {:?}", request_id, handshake_duration * 1000.0, err);
            crate::metrics::upstream_connection_closed(&provider_id, &proxy_id);
            return Err(err);
        }
    };
    
    // CRITICAL FIX: Drive the connection AND send the request concurrently
    // This prevents connection leaks by ensuring both complete properly
    let provider_id_for_conn = provider_id.clone();
    let proxy_id_for_conn = proxy_id.clone();
    let request_id_clone = request_id.clone();
    
    tokio::task::spawn(async move {
        let _task_guard = TokioTaskGuard::new("http_connection");
        
        // Add timeout to prevent stuck tasks (max 30s for cleanup)
        let timeout_result = tokio::time::timeout(
            Duration::from_secs(30),
            conn
        ).await;
        
        match timeout_result {
            Ok(Ok(_)) => {
                // Connection closed successfully
            },
            Ok(Err(err)) => {
                log::warn!("[{}] ⚠️ HTTP connection error: {:?}", request_id_clone, err);
            },
            Err(_) => {
                log::warn!("[{}] ⚠️ Connection cleanup timeout (30s) - force closing", request_id_clone);
            }
        }
        
        crate::metrics::upstream_connection_closed(&provider_id_for_conn, &proxy_id_for_conn);
    });

    // TIMING: HTTP request/response roundtrip
    let t_roundtrip_start = std::time::Instant::now();
    
    // Send request and get response
    let resp = sender.send_request(req).await?;
    
    let roundtrip_duration = t_roundtrip_start.elapsed().as_secs_f64();
    crate::metrics::record_request_step("http_roundtrip", &proxy_id, roundtrip_duration);
    log::debug!("[{}] ✅ HTTP roundtrip completed in {:.3}ms", request_id, roundtrip_duration * 1000.0);
    
    // CRITICAL: Gracefully shutdown the sender to signal completion
    // This tells the connection task that we're done sending
    drop(sender);
    let bytes_used = bytes_written.load(Ordering::Relaxed);
    
    // Apply TMS (Traffic Multiplier System)
    let charged_bytes = (bytes_used as f64 * traffic_multiplier) as usize;
    
    log::info!(
        "[{}] ✅ HTTP response received in {:?}: bytes={} charged={}",
        request_id, t_http_start.elapsed(), bytes_used, charged_bytes
    );
    
    // Record bandwidth metrics (before async spawn)
    crate::metrics::BYTES_TRANSFERRED
        .with_label_values(&[&proxy_id, "total"])
        .inc_by(charged_bytes as f64);

    // Update the user's usage in cache and batch to database (every 40s)
    tokio::task::spawn(async move {
        let _task_guard = TokioTaskGuard::new("usage_tracking");
        
        cache
            .increment_i64(
                &format!("user:{}:plan:{}:used", &username, &proxy_id),
                charged_bytes as i64,
            )
            .await;
        
        // Add to usage batcher (will be flushed to DB every 40s)
        usage_batcher
            .add_user_usage(username.clone(), proxy_id.clone(), charged_bytes as i64)
            .await;
        usage_batcher
            .add_domain_usage(username, proxy_id, domain, charged_bytes as i64)
            .await;
    });

    Ok(resp.map(|b| b.boxed()))
}

fn status_code_to_response(status: StatusCode) -> Response<BoxBody<Bytes, hyper::Error>> {
    let mut builder = Response::builder().status(status);
    
    // For 407 Proxy Authentication Required, add Proxy-Authenticate header
    // This is REQUIRED for Chrome and other browsers to handle proxy auth correctly
    if status == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        builder = builder.header("Proxy-Authenticate", "Basic realm=\"Nexus Proxy\"");
    }
    
    builder.body(empty()).unwrap()
}

fn host_addr(uri: &Uri) -> Option<String> {
    uri.authority().map(|auth| auth.to_string())
}

fn empty() -> BoxBody<Bytes, hyper::Error> {
    Empty::<Bytes>::new()
        .map_err(|never| match never {})
        .boxed()
}

const UPSTREAM_CONNECT_RETRIES: usize = 2;
const UPSTREAM_RETRY_DELAY_MS: u64 = 100;
const UPSTREAM_CONNECT_TIMEOUT_SECS: u64 = 5; // Max 5 seconds per connect attempt

/// v4.4: Split timing structure for bottleneck analysis
/// t0 → t1: Semaphore wait
/// t1 → t2: Pre-connect delay (internal overhead)
/// t2 → t3: Pure TCP connect (actual network time)
pub struct ConnectTimings {
    pub semaphore_wait_secs: f64,
    pub pre_connect_delay_secs: f64,
    pub tcp_connect_pure_secs: f64,
    pub total_secs: f64,
}

/// v4.4: CRITICAL FIX - Returns OwnedSemaphorePermit that MUST be held until TTFB!
/// 
/// The permit is NOT dropped here. Caller must hold it until first byte received from upstream.
/// This prevents thousands of connections piling up waiting for TTFB.
async fn connect_with_handshake_permit(addr: &str, provider: &str) -> io::Result<(TcpStream, usize, ConnectTimings, OwnedSemaphorePermit)> {
    let t0 = std::time::Instant::now();
    
    // ========== PHASE 1: HANDSHAKE SEMAPHORE WAIT ==========
    crate::metrics::pipeline_stage_enter("semaphore_wait");
    crate::metrics::update_semaphore_permits(HANDSHAKE_SEMAPHORE.available_permits(), MAX_CONCURRENT_HANDSHAKES);
    
    // Use acquire_owned() to get an OwnedSemaphorePermit that can be returned
    let permit = match tokio::time::timeout(
        Duration::from_secs(HANDSHAKE_ACQUIRE_TIMEOUT_SECS),
        HANDSHAKE_SEMAPHORE.clone().acquire_owned()
    ).await {
        Ok(Ok(permit)) => {
            let wait_duration = t0.elapsed().as_secs_f64();
            crate::metrics::record_semaphore_acquired(wait_duration);
            crate::metrics::update_semaphore_permits(HANDSHAKE_SEMAPHORE.available_permits(), MAX_CONCURRENT_HANDSHAKES);
            if wait_duration > 1.0 {
                log::warn!("⚠️ Handshake semaphore wait took {:.2}s for {}", wait_duration, addr);
            }
            permit
        },
        Ok(Err(_)) => {
            crate::metrics::pipeline_stage_exit("semaphore_wait");
            return Err(io::Error::new(io::ErrorKind::Other, "Handshake semaphore closed"));
        },
        Err(_timeout) => {
            crate::metrics::pipeline_stage_exit("semaphore_wait");
            let wait_duration = t0.elapsed().as_secs_f64();
            crate::metrics::record_semaphore_timeout(wait_duration);
            log::error!("🔴 Handshake semaphore timeout after {:.2}s - rejecting request to {}", wait_duration, addr);
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("Handshake queue full - timeout after {}s", HANDSHAKE_ACQUIRE_TIMEOUT_SECS)
            ));
        }
    };
    
    crate::metrics::pipeline_stage_exit("semaphore_wait");
    let _tcp_connect_guard = PipelineStageGuard::new("tcp_connect");
    
    let t1 = std::time::Instant::now();
    let semaphore_wait_secs = (t1 - t0).as_secs_f64();
    
    // ========== PHASE 2: TCP CONNECT ==========
    let mut attempt = 0;
    let mut retry_count = 0;
    let mut tcp_connect_pure_secs = 0.0;
    
    let stream = loop {
        attempt += 1;
        let t2 = std::time::Instant::now();
        
        if attempt == 1 {
            let pre_connect = (t2 - t1).as_secs_f64();
            crate::metrics::record_pre_connect_delay(provider, pre_connect);
        }
        
        let timeout_result = tokio::time::timeout(
            Duration::from_secs(TCP_CONNECT_TIMEOUT_SECS),
            TcpStream::connect(addr)
        ).await;
        
        let t3 = std::time::Instant::now();
        tcp_connect_pure_secs = (t3 - t2).as_secs_f64();
        
        match timeout_result {
            Ok(Ok(stream)) => {
                crate::metrics::record_tcp_connect_pure(provider, tcp_connect_pure_secs);
                if let Err(e) = stream.set_nodelay(true) {
                    log::warn!("Failed to set TCP_NODELAY: {}", e);
                }
                break stream;
            },
            Ok(Err(err)) if attempt < UPSTREAM_CONNECT_RETRIES + 1 => {
                retry_count += 1;
                log::warn!("TCP connect attempt {}/{} to {} failed: {}", attempt, UPSTREAM_CONNECT_RETRIES + 1, addr, err);
                sleep(Duration::from_millis(UPSTREAM_RETRY_DELAY_MS)).await;
            },
            Err(_timeout) if attempt < UPSTREAM_CONNECT_RETRIES + 1 => {
                retry_count += 1;
                crate::metrics::record_connect_timeout(provider);
                log::warn!("TCP connect attempt {}/{} to {} timed out", attempt, UPSTREAM_CONNECT_RETRIES + 1, addr);
                sleep(Duration::from_millis(UPSTREAM_RETRY_DELAY_MS)).await;
            },
            Ok(Err(err)) => {
                let error_type = match err.kind() {
                    io::ErrorKind::ConnectionRefused => "refused",
                    io::ErrorKind::NetworkUnreachable => "unreachable",
                    _ => "other"
                };
                crate::metrics::record_connect_error(error_type);
                return Err(err);
            },
            Err(_timeout) => {
                crate::metrics::record_connect_timeout(provider);
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("TCP connect to {} timed out after {}s", addr, TCP_CONNECT_TIMEOUT_SECS)
                ));
            }
        }
    };
    
    let total_secs = t0.elapsed().as_secs_f64();
    let pre_connect_delay_secs = (total_secs - semaphore_wait_secs - tcp_connect_pure_secs).max(0.0);
    
    let timings = ConnectTimings {
        semaphore_wait_secs,
        pre_connect_delay_secs,
        tcp_connect_pure_secs,
        total_secs,
    };
    
    // CRITICAL: Do NOT drop permit here! Return it so it's held until TTFB.
    Ok((stream, retry_count, timings, permit))
}
