use std::sync::Arc;
use tokio::time::{interval, Duration};
use redis::AsyncCommands;

use crate::data::{DataManager, PostgreSQLDataManager};

/// Batches usage updates to reduce database load
/// Uses Redis for atomic operations and persistence
/// Flushes to PostgreSQL every 40 seconds
/// 
/// ConnectionManager is internally multiplexed and thread-safe via Tokio channels
/// No external mutex needed - cloning ConnectionManager reuses the same underlying connection
pub struct UsageBatcher {
    redis_conn: redis::aio::ConnectionManager,
}

impl UsageBatcher {
    pub async fn new(redis_url: &str) -> Result<Self, redis::RedisError> {
        let client = redis::Client::open(redis_url)?;
        // ConnectionManager is internally multiplexed via Tokio channels
        // Multiple clones share the same connection pool
        let conn = client.get_connection_manager().await?;
        Ok(UsageBatcher { 
            redis_conn: conn
        })
    }

    /// Add bytes to user's usage (atomic Redis HINCRBY)
    pub async fn add_user_usage(&self, username: String, plan_id: String, bytes: i64) {
        let key = format!("usage_batch:user:{}:{}", username, plan_id);
        
        let t_start = std::time::Instant::now();
        // Clone is cheap - ConnectionManager uses internal channel multiplexing
        let mut con = self.redis_conn.clone();
        let _: Result<i64, _> = con.hincr(&key, "bytes", bytes).await;
        // Set expiry (safety: auto-cleanup after 2 minutes if flush fails)
        let _: Result<bool, _> = con.expire(&key, 120).await;
        
        let duration = t_start.elapsed().as_secs_f64();
        crate::metrics::record_redis_operation("add_user_usage", duration);
    }

    /// Add bytes to domain usage (atomic Redis HINCRBY)
    pub async fn add_domain_usage(
        &self,
        username: String,
        plan_id: String,
        domain: String,
        bytes: i64,
    ) {
        let key = format!("usage_batch:domain:{}:{}:{}", username, plan_id, domain);
        
        let t_start = std::time::Instant::now();
        // Clone is cheap - ConnectionManager uses internal channel multiplexing
        let mut con = self.redis_conn.clone();
        let _: Result<i64, _> = con.hincr(&key, "bytes", bytes).await;
        // Set expiry (safety: auto-cleanup after 2 minutes)
        let _: Result<bool, _> = con.expire(&key, 120).await;
        
        let duration = t_start.elapsed().as_secs_f64();
        crate::metrics::record_redis_operation("add_domain_usage", duration);
    }

    /// Start background task that flushes to database every 40 seconds
    pub fn start_flush_task(
        self: Arc<Self>,
        data_manager: Arc<PostgreSQLDataManager>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let mut tick = interval(Duration::from_secs(40));
            loop {
                tick.tick().await;
                if let Err(e) = self.flush_to_database(&data_manager).await {
                    log::error!("Failed to flush usage batch to database: {}", e);
                }
            }
        })
    }

    /// Flush all accumulated usage data from Redis to PostgreSQL
    async fn flush_to_database(
        &self,
        data_manager: &PostgreSQLDataManager,
    ) -> Result<(), String> {
        let mut con = self.redis_conn.clone();

        // Flush user usage
        let user_keys: Vec<String> = con
            .keys("usage_batch:user:*")
            .await
            .map_err(|e| format!("Failed to get user keys: {}", e))?;
        crate::metrics::REDIS_USAGE_BATCH_USER_KEYS.set(user_keys.len() as f64);

        if !user_keys.is_empty() {
            log::info!("Flushing {} user usage batches to PostgreSQL", user_keys.len());
            for key in user_keys {
                // Parse key: "usage_batch:user:{username}:{plan_id}"
                let parts: Vec<&str> = key.split(':').collect();
                if parts.len() != 4 {
                    continue;
                }
                let username = parts[2];
                let plan_id = parts[3];

                // Get accumulated bytes and delete key atomically
                let bytes: Option<i64> = con.hget(&key, "bytes").await.ok();
                let _: Result<i64, _> = con.del(&key).await;

                if let Some(bytes) = bytes {
                    if let Err(e) = data_manager
                        .increment_user_usage(username, plan_id, bytes as usize)
                        .await
                    {
                        log::error!(
                            "Failed to flush user usage '{}' plan '{}': {}",
                            username,
                            plan_id,
                            e
                        );
                    } else {
                        // ✅ Check notification thresholds after successful usage update
                        self.check_and_notify_usage_threshold(data_manager, username, plan_id).await;
                    }
                }
            }
        }

        // Flush domain usage
        let domain_keys: Vec<String> = con
            .keys("usage_batch:domain:*")
            .await
            .map_err(|e| format!("Failed to get domain keys: {}", e))?;
        crate::metrics::REDIS_USAGE_BATCH_DOMAIN_KEYS.set(domain_keys.len() as f64);

        if !domain_keys.is_empty() {
            log::info!("Flushing {} domain usage batches to PostgreSQL", domain_keys.len());
            for key in domain_keys {
                // Parse key: "usage_batch:domain:{username}:{plan_id}:{domain}"
                let parts: Vec<&str> = key.split(':').collect();
                if parts.len() < 5 {
                    continue;
                }
                let username = parts[2];
                let plan_id = parts[3];
                let domain = parts[4..].join(":"); // Domain might contain ':'

                // Get accumulated bytes and delete key atomically
                let bytes: Option<i64> = con.hget(&key, "bytes").await.ok();
                let _: Result<i64, _> = con.del(&key).await;

                if let Some(bytes) = bytes {
                    if let Err(e) = data_manager
                        .increment_domain_usage(username, plan_id, &domain, bytes as usize)
                        .await
                    {
                        log::error!(
                            "Failed to flush domain usage '{}' domain '{}': {}",
                            username,
                            domain,
                            e
                        );
                    }
                }
            }
        }

        Ok(())
    }

    /// Check usage thresholds and create notifications
    /// Thresholds: 80%, 90%, 95%, 100% (limit reached)
    /// Uses Soft Limit if set, otherwise uses Balance (limit)
    async fn check_and_notify_usage_threshold(
        &self,
        data_manager: &PostgreSQLDataManager,
        username: &str,
        plan_id: &str,
    ) {
        let pool = data_manager.get_pool();
        
        // Get current usage, total balance, and soft limit
        let result: Result<(i64, i64, i64, i64), _> = sqlx::query_as(
            "SELECT pp.used, pp.total, pp.limit, u.id
             FROM proxy_plans pp
             JOIN users u ON u.id = pp.user_id
             WHERE u.username = $1 AND pp.proxy_id = $2"
        )
        .bind(username)
        .bind(plan_id)
        .fetch_one(pool)
        .await;
        
        if let Ok((used, total, soft_limit, user_id)) = result {
            // Working Limit = Soft Limit (if set and not -1) OR Total Balance
            let working_limit = if soft_limit > 0 {
                soft_limit
            } else {
                total
            };
            
            // Skip if unlimited (-1) or no limit set
            if working_limit <= 0 {
                return;
            }
            
            let usage_percent = (used as f64 / working_limit as f64) * 100.0;
            
            // Determine notification type based on threshold
            let notification_type = if usage_percent >= 100.0 {
                Some("usage_limit_reached")  // At/over limit - proxies down!
            } else if usage_percent >= 95.0 {
                Some("usage_warning_95")  // 5% remaining - critical
            } else if usage_percent >= 90.0 {
                Some("usage_warning_90")  // 10% remaining - warning
            } else if usage_percent >= 80.0 {
                Some("usage_warning_80")  // 20% remaining - heads up
            } else {
                None
            };
            
            if let Some(notif_type) = notification_type {
                // Check if there's already an ACTIVE notification for this threshold
                // CRITICAL: We must handle errors properly, not silently ignore them!
                let existing_result = sqlx::query_as::<_, (i32,)>(
                    "SELECT id FROM user_notifications 
                     WHERE user_id = $1 AND plan_id = $2 AND notification_type = $3 
                     AND is_active = true
                     LIMIT 1"
                )
                .bind(user_id as i32)
                .bind(plan_id)
                .bind(notif_type)
                .fetch_optional(pool)
                .await;
                
                match existing_result {
                    Ok(Some((existing_id,))) => {
                        // Already have active notification - skip to prevent spam
                        log::debug!(
                            "⏭️  Skipping notification for user '{}' plan '{}' type '{}' - already exists (ID: {})",
                            username, plan_id, notif_type, existing_id
                        );
                        return;
                    }
                    Ok(None) => {
                        // No existing notification - proceed to create one
                        log::debug!(
                            "✅ No existing notification found for user '{}' plan '{}' type '{}' - creating new one",
                            username, plan_id, notif_type
                        );
                    }
                    Err(e) => {
                        // Database error - ABORT to prevent spam!
                        log::error!(
                            "❌ Failed to check existing notifications for user '{}' plan '{}': {} - ABORTING to prevent spam!",
                            username, plan_id, e
                        );
                        return;
                    }
                }
                
                log::info!(
                    "📢 Creating notification for user '{}' plan '{}' type '{}' at {:.1}% usage",
                    username, plan_id, notif_type, usage_percent
                );
                
                // If we're creating a NEW notification, resolve old ones from DIFFERENT thresholds
                // Example: User crossed from 80% -> 90%, so resolve the old 80% notification
                if let Err(e) = sqlx::query(
                    "UPDATE user_notifications 
                     SET is_active = false, resolved_at = NOW()
                     WHERE user_id = $1 AND plan_id = $2 AND is_active = true
                     AND notification_type != $3"
                )
                .bind(user_id as i32)
                .bind(plan_id)
                .bind(notif_type)
                .execute(pool)
                .await
                {
                    log::error!(
                        "Failed to resolve old notifications for user '{}' plan '{}': {}",
                        username, plan_id, e
                    );
                }
                
                // Create new notification
                match sqlx::query(
                    "INSERT INTO user_notifications 
                     (user_id, username, plan_id, notification_type, usage_percent, bytes_used, bytes_limit, is_active)
                     VALUES ($1, $2, $3, $4, $5, $6, $7, true)"
                )
                .bind(user_id as i32)
                .bind(username)
                .bind(plan_id)
                .bind(notif_type)
                .bind(usage_percent)
                .bind(used)
                .bind(working_limit)
                .execute(pool)
                .await
                {
                    Ok(_) => {
                        log::info!(
                            "📬 Notification: user='{}' plan='{}' type='{}' usage={:.2}% ({}/{} bytes, soft_limit={})",
                            username, plan_id, notif_type, usage_percent, used, working_limit,
                            if soft_limit > 0 { "yes" } else { "no" }
                        );
                    }
                    Err(e) => {
                        log::error!(
                            "Failed to create notification for user '{}' plan '{}': {}",
                            username, plan_id, e
                        );
                    }
                }
            } else {
                // User is below 80% - mark any active notifications as resolved
                if let Err(e) = sqlx::query(
                    "UPDATE user_notifications 
                     SET is_active = false, resolved_at = NOW()
                     WHERE user_id = $1 AND plan_id = $2 AND is_active = true"
                )
                .bind(user_id as i32)
                .bind(plan_id)
                .execute(pool)
                .await
                {
                    log::error!(
                        "Failed to resolve notifications for user '{}' plan '{}' (below 80%): {}",
                        username, plan_id, e
                    );
                }
            }
        }
    }

    /// Manual flush (useful for graceful shutdown)
    pub async fn flush(&self, data_manager: &PostgreSQLDataManager) {
        if let Err(e) = self.flush_to_database(data_manager).await {
            log::error!("Failed to flush usage batch on shutdown: {}", e);
        }
    }
}

