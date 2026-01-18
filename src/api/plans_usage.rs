use rocket::{get, serde::json::Json, State};
use serde::Serialize;
use std::sync::Arc;
use chrono::Utc;

use crate::{api::auth::ApiKey, data::PostgreSQLDataManager};

#[derive(Serialize)]
pub struct PlanUsageResponse {
    pub plan_id: String,
    pub total_users: i64,
    pub total_used_bytes: i64,
    pub total_used_gb: f64,
    pub total_balance_bytes: i64,
    pub total_balance_gb: f64,
    pub usage_percent: f64,
}

#[derive(Serialize)]
pub struct PlansUsageSummary {
    pub timestamp: String,
    pub plans: Vec<PlanUsageResponse>,
    pub grand_total_used_gb: f64,
    pub grand_total_balance_gb: f64,
}

/// GET /api/admin/stats/plans-usage
/// 
/// **Lightweight endpoint for hourly usage scraping**
/// 
/// Returns aggregated usage statistics per plan without user-level details.
/// Perfect for comparing Nexus tracking vs Provider billing.
/// 
/// **Performance:** <10ms (single optimized query)
/// 
/// **Auth:** Required (Bearer token)
/// 
/// **Example:**
/// ```bash
/// curl -H "Authorization: Bearer nexus-admin-2024-secure-key" \
///      http://localhost:5000/api/admin/stats/plans-usage
/// ```
/// 
/// **Response:**
/// ```json
/// {
///   "timestamp": "2026-01-11T10:00:00Z",
///   "plans": [
///     {
///       "plan_id": "SOLVE",
///       "total_users": 17,
///       "total_used_bytes": 134779058036,
///       "total_used_gb": 125.52,
///       "total_balance_bytes": 663679821414,
///       "total_balance_gb": 618.10,
///       "usage_percent": 20.3
///     }
///   ],
///   "grand_total_used_gb": 909.56,
///   "grand_total_balance_gb": 4959.30
/// }
/// ```
#[get("/api/admin/stats/plans-usage")]
pub async fn get_plans_usage(
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<PlansUsageSummary>, rocket::http::Status> {
    let pool = data_manager.get_pool();
    
    // Single optimized query - GROUP BY plan_id
    let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        r#"
        SELECT 
            pp.proxy_id,
            COUNT(DISTINCT pp.user_id)::bigint,
            COALESCE(SUM(pp.used), 0),
            COALESCE(SUM(pp.total), 0)
        FROM proxy_plans pp
        GROUP BY pp.proxy_id
        ORDER BY pp.proxy_id
        "#
    )
    .fetch_all(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to fetch plans usage: {}", e);
        rocket::http::Status::InternalServerError
    })?;
    
    let plans: Vec<PlanUsageResponse> = rows
        .into_iter()
        .map(|(plan_id, total_users, total_used_bytes, total_balance_bytes)| {
            let total_used_gb = total_used_bytes as f64 / 1_073_741_824.0;
            let total_balance_gb = total_balance_bytes as f64 / 1_073_741_824.0;
            let usage_percent = if total_balance_bytes > 0 {
                (total_used_bytes as f64 / total_balance_bytes as f64) * 100.0
            } else {
                0.0
            };
            
            PlanUsageResponse {
                plan_id,
                total_users,
                total_used_bytes,
                total_used_gb,
                total_balance_bytes,
                total_balance_gb,
                usage_percent,
            }
        })
        .collect();
    
    let grand_total_used_gb = plans.iter().map(|p| p.total_used_gb).sum();
    let grand_total_balance_gb = plans.iter().map(|p| p.total_balance_gb).sum();
    
    let timestamp = Utc::now().to_rfc3339();
    
    Ok(Json(PlansUsageSummary {
        timestamp,
        plans,
        grand_total_used_gb,
        grand_total_balance_gb,
    }))
}

