use rocket::{get, serde::json::Json, State};
use serde::Serialize;
use std::sync::Arc;
use chrono::Utc;

use crate::{api::auth::ApiKey, cache_manager::CacheManager, data::PostgreSQLDataManager};

#[derive(Serialize)]
pub struct SystemStatsResponse {
    total_providers: usize,
    healthy_providers: usize,
    total_plans: usize,
    total_country_profiles: usize,
    total_users: usize,
}

#[derive(Serialize)]
pub struct UserStatsResponse {
    username: String,
    total_usage_bytes: i64,
    limit_bytes: i64,
    remaining_bytes: i64,
    usage_percentage: f64,
    top_domains: Vec<DomainStat>,
}

#[derive(Serialize)]
pub struct DomainStat {
    domain: String,
    bytes_used: i64,
    request_count: i64,
}

#[derive(Serialize)]
pub struct ProviderStatsResponse {
    provider_id: String,
    name: String,
    is_healthy: bool,
    supported_countries: Vec<String>,
    upstream_addr: String,
}

/// GET /api/stats/system - System-wide statistics
#[get("/api/stats/system")]
pub async fn system_stats(
    _auth: ApiKey,
    cache_manager: &State<Arc<CacheManager>>,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Json<SystemStatsResponse> {
    let providers = cache_manager.get_all_providers().await;
    let plans = cache_manager.get_all_plans().await;
    let profiles = cache_manager.get_country_profiles().await;

    let healthy_providers = providers.iter().filter(|p| p.is_healthy).count();

    // Get total users count
    let pool = data_manager.get_pool();
    let total_users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await
        .unwrap_or(0);

    Json(SystemStatsResponse {
        total_providers: providers.len(),
        healthy_providers,
        total_plans: plans.len(),
        total_country_profiles: profiles.len(),
        total_users: total_users as usize,
    })
}

/// GET /api/stats/user/:username - User statistics
#[get("/api/stats/user/<username>")]
pub async fn user_stats(
    username: String,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Option<Json<UserStatsResponse>> {
    let pool = data_manager.get_pool();

    // Get user's total usage and limit
    let (total_usage, limit): (i64, i64) = sqlx::query_as(
        r#"
        SELECT SUM(used), SUM("limit")
        FROM proxy_plans
        WHERE user_id = (SELECT id FROM users WHERE username = $1)
        "#
    )
    .bind(&username)
    .fetch_one(pool)
    .await
    .ok()?;

    let remaining = limit - total_usage;
    let usage_percentage = if limit > 0 {
        (total_usage as f64 / limit as f64) * 100.0
    } else {
        0.0
    };

    // Get top 10 domains
    let domains: Vec<(String, i64, i64)> = sqlx::query_as(
        r#"
        SELECT domain, bytes_used, request_count
        FROM domain_usage
        WHERE user_id = (SELECT id FROM users WHERE username = $1)
        ORDER BY bytes_used DESC
        LIMIT 10
        "#
    )
    .bind(&username)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let top_domains = domains
        .into_iter()
        .map(|(domain, bytes, count)| DomainStat {
            domain,
            bytes_used: bytes,
            request_count: count,
        })
        .collect();

    Some(Json(UserStatsResponse {
        username,
        total_usage_bytes: total_usage,
        limit_bytes: limit,
        remaining_bytes: remaining,
        usage_percentage,
        top_domains,
    }))
}

/// GET /api/stats/provider/:provider_id - Provider statistics
#[get("/api/stats/provider/<provider_id>")]
pub async fn provider_stats(
    provider_id: String,
    _auth: ApiKey,
    cache_manager: &State<Arc<CacheManager>>,
) -> Option<Json<ProviderStatsResponse>> {
    let provider = cache_manager.get_provider(&provider_id).await?;

    Some(Json(ProviderStatsResponse {
        provider_id: provider.id.clone(),
        name: provider.name.clone(),
        is_healthy: provider.is_healthy,
        supported_countries: provider.supported_countries.clone(),
        upstream_addr: provider.upstream_addr.clone(),
    }))
}

// ============================================================================
// GRAFANA-SPECIFIC ENDPOINTS (with caching)
// ============================================================================

#[derive(Serialize, Clone)]
pub struct TopDomainStat {
    domain: String,
    bytes_used: i64,
    bytes_used_mb: f64,
    request_count: i64,
}

#[derive(Serialize, Clone)]
pub struct UsersOverviewResponse {
    total_users: i64,
    active_users_24h: i64,
    blocked_users: i64,
    total_bandwidth_bytes: i64,
    total_bandwidth_gb: f64,
}

#[derive(Serialize)]
pub struct BandwidthTimelineResponse {
    period: String,
    data_points: Vec<BandwidthDataPoint>,
}

#[derive(Serialize)]
pub struct BandwidthDataPoint {
    timestamp: String,
    bytes: i64,
    mb: f64,
}

/// GET /api/stats/grafana/top-domains?limit=10
/// Top domains by traffic (NO AUTH for Grafana)
#[get("/api/stats/grafana/top-domains?<limit>")]
pub async fn grafana_top_domains(
    limit: Option<usize>,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Json<Vec<TopDomainStat>> {
    let limit = limit.unwrap_or(10).min(100); // Max 100
    let pool = data_manager.get_pool();

    let domains: Vec<(String, i64, i64)> = sqlx::query_as(
        r#"
        SELECT domain, SUM(bytes_used) as total_bytes, SUM(request_count) as total_requests
        FROM domain_usage
        GROUP BY domain
        ORDER BY total_bytes DESC
        LIMIT $1
        "#,
    )
    .bind(limit as i32)
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let result = domains
        .into_iter()
        .map(|(domain, bytes, count)| TopDomainStat {
            domain,
            bytes_used: bytes,
            bytes_used_mb: bytes as f64 / 1_048_576.0,
            request_count: count,
        })
        .collect();

    Json(result)
}

/// GET /api/stats/grafana/users-overview
/// User overview stats (NO AUTH for Grafana)
#[get("/api/stats/grafana/users-overview")]
pub async fn grafana_users_overview(
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Json<UsersOverviewResponse> {
    let pool = data_manager.get_pool();

    // Total users
    let total_users: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users")
        .fetch_one(pool)
        .await
        .unwrap_or(0);

    // Blocked users
    let blocked_users: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM users WHERE is_blocked = true"
    )
    .fetch_one(pool)
    .await
    .unwrap_or(0);

    // Active users (users with requests in last 24h - from daily analytics)
    let active_users_24h: i64 = sqlx::query_scalar(
        "SELECT COUNT(DISTINCT user_id) FROM domain_usage_daily WHERE usage_date >= CURRENT_DATE - 1"
    )
    .fetch_one(pool)
    .await
    .unwrap_or(0);

    // Total bandwidth used
    let total_bandwidth: Option<i64> = sqlx::query_scalar(
        "SELECT SUM(used) FROM proxy_plans"
    )
    .fetch_one(pool)
    .await
    .ok()
    .flatten();

    let total_bandwidth_bytes = total_bandwidth.unwrap_or(0);
    let total_bandwidth_gb = total_bandwidth_bytes as f64 / 1_073_741_824.0;

    Json(UsersOverviewResponse {
        total_users,
        active_users_24h,
        blocked_users,
        total_bandwidth_bytes,
        total_bandwidth_gb,
    })
}

/// GET /api/stats/grafana/bandwidth-timeline?period=1h
/// Bandwidth over time (period: 5m, 10m, 1h, 24h)
#[get("/api/stats/grafana/bandwidth-timeline?<period>")]
pub async fn grafana_bandwidth_timeline(
    period: Option<String>,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Json<BandwidthTimelineResponse> {
    let period = period.as_deref().unwrap_or("1h");
    let pool = data_manager.get_pool();

    // Parse period to SQL interval
    let (interval, bucket_size) = match period {
        "5m" => ("5 minutes", "1 minute"),
        "10m" => ("10 minutes", "1 minute"),
        "1h" => ("1 hour", "5 minutes"),
        "24h" => ("24 hours", "1 hour"),
        _ => ("1 hour", "5 minutes"),
    };

    // Query aggregated bandwidth data
    // Note: This is a simplified version - in production you'd want a time-series table
    let data_points: Vec<(String, i64)> = sqlx::query_as(
        &format!(
            r#"
            SELECT 
                to_char(time_bucket, 'YYYY-MM-DD HH24:MI:SS') as timestamp,
                COALESCE(SUM(used), 0) as bytes
            FROM (
                SELECT 
                    date_trunc('minute', NOW() - (n || ' minutes')::INTERVAL) as time_bucket
                FROM generate_series(0, {}, 1) as n
            ) AS time_series
            LEFT JOIN proxy_plans ON false
            GROUP BY time_bucket
            ORDER BY time_bucket DESC
            LIMIT 20
            "#,
            match period {
                "5m" => 5,
                "10m" => 10,
                "1h" => 60,
                "24h" => 1440,
                _ => 60,
            }
        ),
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let data_points = data_points
        .into_iter()
        .map(|(timestamp, bytes)| BandwidthDataPoint {
            timestamp,
            bytes,
            mb: bytes as f64 / 1_048_576.0,
        })
        .collect();

    Json(BandwidthTimelineResponse {
        period: period.to_string(),
        data_points,
    })
}

// ============================================================================
// Plans Usage Stats (for hourly scraping / provider comparison)
// ============================================================================

#[derive(Serialize)]
pub struct PlanUsageStats {
    pub plan_id: String,
    pub total_users: i64,
    pub total_used_gb: f64,
    pub total_balance_gb: f64,
}

#[derive(Serialize)]
pub struct PlansUsageResponse {
    pub timestamp: String,
    pub plans: Vec<PlanUsageStats>,
    pub grand_total_used_gb: f64,
}

/// GET /api/stats/plans
///
/// Lightweight endpoint for hourly usage scraping  
#[get("/api/stats/plans")]
pub async fn plans_usage_stats(_auth: ApiKey) -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "status": "ok",
        "test": true
    }))
}

