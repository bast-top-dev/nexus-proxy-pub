use rocket::{put, State, serde::json::Json};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::data::PostgreSQLDataManager;
use super::auth::ApiKey;

#[derive(Deserialize)]
pub struct UpdateMultiplierRequest {
    pub multiplier: Option<f64>, // NULL to use global default
}

#[derive(Serialize)]
pub struct MultiplierResponse {
    pub success: bool,
    pub username: String,
    pub multiplier: Option<f64>,
    pub message: String,
}

/// PUT /api/admin/users/:username/traffic-multiplier
/// 
/// Set per-user traffic multiplier (TMS)
/// 
/// **Request Body:**
/// ```json
/// {
///   "multiplier": 1.05  // or null for global default
/// }
/// ```
/// 
/// **Examples:**
/// - Normal user (5% markup): `{"multiplier": 1.05}`
/// - VIP user (no markup): `{"multiplier": 1.00}`
/// - Use global default: `{"multiplier": null}`
#[put("/api/admin/users/<username>/traffic-multiplier", data = "<request>")]
pub async fn update_traffic_multiplier(
    username: String,
    request: Json<UpdateMultiplierRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<MultiplierResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();
    
    // Validate multiplier (must be positive if set)
    if let Some(multiplier) = request.multiplier {
        if multiplier <= 0.0 {
            return Err(rocket::http::Status::BadRequest);
        }
    }
    
    // Update multiplier in database
    sqlx::query("UPDATE users SET traffic_multiplier = $1 WHERE username = $2")
        .bind(request.multiplier)
        .bind(&username)
        .execute(pool)
        .await
        .map_err(|e| {
            log::error!("Failed to update traffic multiplier for user '{}': {}", username, e);
            rocket::http::Status::InternalServerError
        })?;
    
    let message = match request.multiplier {
        Some(m) => format!("Traffic multiplier set to {}× for user '{}'", m, username),
        None => format!("Traffic multiplier reset to global default (1.0×) for user '{}'", username),
    };
    
    log::info!("{}", message);
    
    Ok(Json(MultiplierResponse {
        success: true,
        username,
        multiplier: request.multiplier,
        message,
    }))
}

/// GET /api/admin/users/:username/traffic-multiplier
/// 
/// Get user's traffic multiplier
#[rocket::get("/api/admin/users/<username>/traffic-multiplier")]
pub async fn get_traffic_multiplier(
    username: String,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<MultiplierResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();
    
    let row: (Option<f64>,) = sqlx::query_as("SELECT traffic_multiplier::float8 FROM users WHERE username = $1")
        .bind(&username)
        .fetch_one(pool)
        .await
        .map_err(|_| rocket::http::Status::NotFound)?;
    
    Ok(Json(MultiplierResponse {
        success: true,
        username,
        multiplier: row.0,
        message: format!("Multiplier: {}×", row.0.unwrap_or(1.0)),
    }))
}

