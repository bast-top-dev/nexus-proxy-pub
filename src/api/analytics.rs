use rocket::{get, serde::json::Json, State};
use serde::Serialize;
use std::sync::Arc;

use crate::{api::auth::ApiKey, data::PostgreSQLDataManager};

// ============================================================================
// Response Structures
// ============================================================================

#[derive(Serialize, Debug)]
pub struct DomainTrafficResponse {
    pub username: String,
    pub days: i32,
    pub total_domains: usize,
    pub total_bytes: i64,
    pub total_requests: i64,
    pub domains: Vec<DomainTrafficEntry>,
}

#[derive(Serialize, Debug)]
pub struct DomainTrafficEntry {
    pub plan_id: String,
    pub domain: String,
    pub date: String, // YYYY-MM-DD
    pub bytes_used: i64,
    pub bytes_gb: f64,
    pub request_count: i64,
}

#[derive(Serialize, Debug)]
pub struct DailyUsageResponse {
    pub username: String,
    pub plan_id: Option<String>,
    pub days: i32,
    pub total_bytes: i64,
    pub total_gb: f64,
    pub daily: Vec<DailyUsageEntry>,
}

#[derive(Serialize, Debug)]
pub struct DailyUsageEntry {
    pub date: String, // YYYY-MM-DD
    pub bytes: i64,
    pub gb: f64,
    pub requests: i64,
}

#[derive(Serialize, Debug)]
pub struct UsageSummaryResponse {
    pub username: String,
    pub plan_id: Option<String>,
    pub period_days: i32,
    pub total_bytes: i64,
    pub total_gb: f64,
    pub today_bytes: i64,
    pub today_gb: f64,
    pub yesterday_bytes: i64,
    pub yesterday_gb: f64,
}

// ============================================================================
// API Endpoints
// ============================================================================

/// GET /api/users/:username/domain-traffic?days=7&plan_id=SOLVE
/// 
/// Returns detailed domain traffic for the last N days (default: 7)
/// Optionally filter by plan_id
/// 
/// **Auth:** Required (Bearer token)
/// 
/// **Example:**
/// ```bash
/// curl -H "Authorization: Bearer nexus-admin-2024-secure-key" \
///      "http://localhost:5000/api/users/testuser/domain-traffic?days=7&plan_id=SOLVE"
/// ```
#[get("/api/users/<username>/domain-traffic?<days>&<plan_id>")]
pub async fn get_domain_traffic(
    username: String,
    days: Option<i32>,
    plan_id: Option<String>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Option<Json<DomainTrafficResponse>> {
    let days = days.unwrap_or(7).min(14); // Max 14 days
    let pool = data_manager.get_pool();

    // Execute query with optional plan_id filter
    let rows: Vec<(String, String, String, i64, i64)> = if let Some(plan) = plan_id.as_ref() {
        sqlx::query_as(
            r#"
            SELECT plan_id, domain, usage_date::text, bytes_used, request_count
            FROM domain_usage_daily
            WHERE user_id = (SELECT id FROM users WHERE username = $1)
              AND usage_date >= CURRENT_DATE - $2::int
              AND plan_id = $3
            ORDER BY usage_date DESC, bytes_used DESC
            LIMIT 100
            "#
        )
        .bind(&username)
        .bind(days)
        .bind(plan)
        .fetch_all(pool)
        .await
        .ok()?
    } else {
        sqlx::query_as(
            r#"
            SELECT plan_id, domain, usage_date::text, bytes_used, request_count
            FROM domain_usage_daily
            WHERE user_id = (SELECT id FROM users WHERE username = $1)
              AND usage_date >= CURRENT_DATE - $2::int
            ORDER BY usage_date DESC, bytes_used DESC
            LIMIT 100
            "#
        )
        .bind(&username)
        .bind(days)
        .fetch_all(pool)
        .await
        .ok()?
    };

    // Transform to response
    let domains: Vec<DomainTrafficEntry> = rows
        .into_iter()
        .map(|(plan_id, domain, date, bytes, requests)| DomainTrafficEntry {
            plan_id,
            domain,
            date,
            bytes_used: bytes,
            bytes_gb: bytes as f64 / 1_073_741_824.0,
            request_count: requests,
        })
        .collect();

    let total_bytes: i64 = domains.iter().map(|d| d.bytes_used).sum();
    let total_requests: i64 = domains.iter().map(|d| d.request_count).sum();
    let total_domains = domains.len();

    Some(Json(DomainTrafficResponse {
        username,
        days,
        total_domains,
        total_bytes,
        total_requests,
        domains,
    }))
}

/// GET /api/stats/user/:username/daily?days=14&plan_id=SOLVE
/// 
/// Returns daily usage aggregated by date (for charts)
/// Optionally filter by plan_id
/// 
/// **Auth:** Required (Bearer token)
/// 
/// **Example:**
/// ```bash
/// curl -H "Authorization: Bearer nexus-admin-2024-secure-key" \
///      "http://localhost:5000/api/stats/user/testuser/daily?days=14&plan_id=SOLVE"
/// ```
#[get("/api/stats/user/<username>/daily?<days>&<plan_id>")]
pub async fn get_daily_usage(
    username: String,
    days: Option<i32>,
    plan_id: Option<String>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Option<Json<DailyUsageResponse>> {
    let days = days.unwrap_or(14).min(90); // Max 90 days
    let pool = data_manager.get_pool();

    // Execute query with optional plan_id filter
    let rows: Vec<(String, i64, i64)> = if let Some(plan) = plan_id.as_ref() {
        sqlx::query_as(
            r#"
            SELECT 
                usage_date::text,
                COALESCE(SUM(bytes_used), 0)::BIGINT as total_bytes,
                COALESCE(SUM(request_count), 0)::BIGINT as total_requests
            FROM domain_usage_daily
            WHERE user_id = (SELECT id FROM users WHERE username = $1)
              AND usage_date >= CURRENT_DATE - $2::int
              AND plan_id = $3
            GROUP BY usage_date
            ORDER BY usage_date DESC
            "#
        )
        .bind(&username)
        .bind(days)
        .bind(plan)
        .fetch_all(pool)
        .await
        .ok()?
    } else {
        sqlx::query_as(
            r#"
            SELECT 
                usage_date::text,
                COALESCE(SUM(bytes_used), 0)::BIGINT as total_bytes,
                COALESCE(SUM(request_count), 0)::BIGINT as total_requests
            FROM domain_usage_daily
            WHERE user_id = (SELECT id FROM users WHERE username = $1)
              AND usage_date >= CURRENT_DATE - $2::int
            GROUP BY usage_date
            ORDER BY usage_date DESC
            "#
        )
        .bind(&username)
        .bind(days)
        .fetch_all(pool)
        .await
        .ok()?
    };

    // Transform to response
    let daily: Vec<DailyUsageEntry> = rows
        .into_iter()
        .map(|(date, bytes, requests)| DailyUsageEntry {
            date,
            bytes,
            gb: bytes as f64 / 1_073_741_824.0,
            requests,
        })
        .collect();

    let total_bytes: i64 = daily.iter().map(|d| d.bytes).sum();
    let total_gb = total_bytes as f64 / 1_073_741_824.0;

    Some(Json(DailyUsageResponse {
        username,
        plan_id,
        days,
        total_bytes,
        total_gb,
        daily,
    }))
}

/// GET /api/stats/user/:username/summary?days=14&plan_id=SOLVE
/// 
/// Returns usage summary (today, yesterday, total for period)
/// Optionally filter by plan_id
/// 
/// **Auth:** Required (Bearer token)
/// 
/// **Example:**
/// ```bash
/// curl -H "Authorization: Bearer nexus-admin-2024-secure-key" \
///      "http://localhost:5000/api/stats/user/testuser/summary?days=14"
/// ```
#[get("/api/stats/user/<username>/summary?<days>&<plan_id>")]
pub async fn get_usage_summary(
    username: String,
    days: Option<i32>,
    plan_id: Option<String>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Option<Json<UsageSummaryResponse>> {
    let days = days.unwrap_or(14).min(90);
    let pool = data_manager.get_pool();

    // Get total bytes for period
    let total_query = if let Some(ref plan) = plan_id {
        sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COALESCE(SUM(bytes_used), 0)
            FROM domain_usage_daily
            WHERE user_id = (SELECT id FROM users WHERE username = $1)
              AND usage_date >= CURRENT_DATE - $2::int
              AND plan_id = $3
            "#
        )
        .bind(&username)
        .bind(days)
        .bind(plan)
        .fetch_one(pool)
        .await
        .ok()?
    } else {
        sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COALESCE(SUM(bytes_used), 0)
            FROM domain_usage_daily
            WHERE user_id = (SELECT id FROM users WHERE username = $1)
              AND usage_date >= CURRENT_DATE - $2::int
            "#
        )
        .bind(&username)
        .bind(days)
        .fetch_one(pool)
        .await
        .ok()?
    };

    // Get today's usage
    let today_query = if let Some(ref plan) = plan_id {
        sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COALESCE(SUM(bytes_used), 0)
            FROM domain_usage_daily
            WHERE user_id = (SELECT id FROM users WHERE username = $1)
              AND usage_date = CURRENT_DATE
              AND plan_id = $2
            "#
        )
        .bind(&username)
        .bind(plan)
        .fetch_one(pool)
        .await
        .ok()?
    } else {
        sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COALESCE(SUM(bytes_used), 0)
            FROM domain_usage_daily
            WHERE user_id = (SELECT id FROM users WHERE username = $1)
              AND usage_date = CURRENT_DATE
            "#
        )
        .bind(&username)
        .fetch_one(pool)
        .await
        .ok()?
    };

    // Get yesterday's usage
    let yesterday_query = if let Some(ref plan) = plan_id {
        sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COALESCE(SUM(bytes_used), 0)
            FROM domain_usage_daily
            WHERE user_id = (SELECT id FROM users WHERE username = $1)
              AND usage_date = CURRENT_DATE - 1
              AND plan_id = $2
            "#
        )
        .bind(&username)
        .bind(plan)
        .fetch_one(pool)
        .await
        .ok()?
    } else {
        sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COALESCE(SUM(bytes_used), 0)
            FROM domain_usage_daily
            WHERE user_id = (SELECT id FROM users WHERE username = $1)
              AND usage_date = CURRENT_DATE - 1
            "#
        )
        .bind(&username)
        .fetch_one(pool)
        .await
        .ok()?
    };

    Some(Json(UsageSummaryResponse {
        username,
        plan_id,
        period_days: days,
        total_bytes: total_query,
        total_gb: total_query as f64 / 1_073_741_824.0,
        today_bytes: today_query,
        today_gb: today_query as f64 / 1_073_741_824.0,
        yesterday_bytes: yesterday_query,
        yesterday_gb: yesterday_query as f64 / 1_073_741_824.0,
    }))
}

