use std::sync::Arc;
use rocket::{get, State, serde::json::Json, http::Status};
use serde::Serialize;

use crate::data::PostgreSQLDataManager;

#[derive(Serialize)]
pub struct DomainStats {
    domain: String,
    bytes_used: i64,
    request_count: i64,
    last_used_at: String,
}

#[derive(Serialize)]
pub struct DomainUsageResponse {
    username: String,
    total_domains: usize,
    domains: Vec<DomainStats>,
}

#[get("/api/users/<username>/domains?<limit>")]
pub async fn route(
    username: String,
    limit: Option<usize>,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<DomainUsageResponse>, Status> {
    let limit = limit.unwrap_or(50); // Default: Top 50 domains
    
    // Query domain usage from database
    let pool = data_manager.get_pool();
    let rows: Vec<(String, i64, i64, String)> = sqlx::query_as(
        r#"
        SELECT 
            d.domain, 
            SUM(d.bytes_used) as bytes_used, 
            SUM(d.request_count) as request_count,
            MAX(d.usage_date)::text as last_used_at
        FROM domain_usage_daily d
        JOIN users u ON d.user_id = u.id
        WHERE u.username = $1
        GROUP BY d.domain
        ORDER BY bytes_used DESC
        LIMIT $2
        "#
    )
    .bind(&username)
    .bind(limit as i64)
    .fetch_all(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to fetch domain usage for '{}': {}", username, e);
        Status::InternalServerError
    })?;

    let domains: Vec<DomainStats> = rows
        .into_iter()
        .map(|row| DomainStats {
            domain: row.0,
            bytes_used: row.1,
            request_count: row.2,
            last_used_at: row.3,
        })
        .collect();

    let total_domains = domains.len();

    Ok(Json(DomainUsageResponse {
        username,
        total_domains,
        domains,
    }))
}

