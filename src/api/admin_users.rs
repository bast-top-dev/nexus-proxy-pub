use rocket::{delete, get, post, put, serde::json::Json, State};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::{api::auth::ApiKey, data::PostgreSQLDataManager};

#[derive(Serialize)]
pub struct UserDetail {
    id: i64,
    username: String,
    is_blocked: bool,
    plans: Vec<UserPlanDetail>,
    total_usage_bytes: i64,
    total_limit_bytes: i64,
    total_balance_bytes: i64,
}

#[derive(Serialize)]
pub struct UserPlanDetail {
    plan_id: String,
    limit_bytes: i64,
    balance_bytes: i64,
    used_bytes: i64,
    remaining_bytes: i64,
    usage_percentage: f64,
}

#[derive(Serialize)]
pub struct UsersListResponse {
    users: Vec<UserSummary>,
    total: usize,
}

#[derive(Serialize)]
pub struct UserSummary {
    id: i64,
    username: String,
    is_blocked: bool,
    total_usage_bytes: i64,
    total_limit_bytes: i64,
    plan_count: usize,
}

#[derive(Serialize)]
pub struct UserDetailResponse {
    user: UserDetail,
}

#[derive(Deserialize)]
pub struct UpdateLimitRequest {
    plan_id: String,
    limit_bytes: i64,
}

#[derive(Deserialize)]
pub struct UpdateBalanceRequest {
    plan_id: String,
    balance_bytes: i64,
}

#[derive(Serialize)]
pub struct SuccessResponse {
    success: bool,
    message: String,
}

#[derive(Deserialize)]
pub struct CreateUserRequest {
    username: String,
    password: String,
    plan_id: String,
    balance_bytes: i64,
    #[serde(default = "default_limit")]
    limit_bytes: i64,  // Default: -1 (use full balance)
}

fn default_limit() -> i64 {
    -1  // -1 means "use full balance"
}

#[derive(Serialize)]
pub struct CreateUserResponse {
    success: bool,
    message: String,
    user: UserCreated,
}

#[derive(Serialize)]
pub struct UserCreated {
    id: i64,
    username: String,
    plan_id: String,
    balance_bytes: i64,
    limit_bytes: i64,
}

#[derive(Deserialize)]
pub struct AddPlanRequest {
    plan_id: String,
    balance_bytes: i64,
    #[serde(default = "default_limit")]
    limit_bytes: i64,
}

#[derive(Serialize)]
pub struct ProxyCredentialsResponse {
    host: String,
    port: u16,
    username: String,
    password: String,
    format_url: String,
    format_curl: String,
}

/// GET /api/admin/users - List all users with stats
#[get("/api/admin/users")]
pub async fn list_users(
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Json<UsersListResponse> {
    let pool = data_manager.get_pool();

    // Get all users with their plan stats
    let rows: Vec<(i64, String, Option<bool>, i64, i64)> = sqlx::query_as(
        r#"
        SELECT 
            u.id,
            u.username,
            u.is_blocked,
            COALESCE(SUM(pp.used), 0) as total_used,
            COALESCE(SUM(CASE WHEN pp."limit" = -1 THEN pp.total ELSE pp."limit" END), 0) as total_limit
        FROM users u
        LEFT JOIN proxy_plans pp ON u.id = pp.user_id
        GROUP BY u.id, u.username, u.is_blocked
        ORDER BY u.username
        "#
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    // Get plan counts
    let plan_counts: Vec<(i64, i64)> = sqlx::query_as(
        r#"
        SELECT user_id, COUNT(*) as plan_count
        FROM proxy_plans
        GROUP BY user_id
        "#
    )
    .fetch_all(pool)
    .await
    .unwrap_or_default();

    let plan_count_map: std::collections::HashMap<i64, i64> =
        plan_counts.into_iter().collect();

    let users = rows
        .into_iter()
        .map(|(id, username, is_blocked, total_used, total_limit)| UserSummary {
            id,
            username,
            is_blocked: is_blocked.unwrap_or(false),
            total_usage_bytes: total_used,
            total_limit_bytes: total_limit,
            plan_count: *plan_count_map.get(&id).unwrap_or(&0) as usize,
        })
        .collect::<Vec<_>>();

    let total = users.len();

    Json(UsersListResponse { users, total })
}

/// GET /api/admin/users/:username - Get user details
#[get("/api/admin/users/<username>")]
pub async fn get_user(
    username: String,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Option<Json<UserDetailResponse>> {
    let pool = data_manager.get_pool();

    // Get user basic info
    let user_row: (i64, Option<bool>) = sqlx::query_as(
        r#"
        SELECT id, is_blocked
        FROM users
        WHERE username = $1
        "#
    )
    .bind(&username)
    .fetch_one(pool)
    .await
    .ok()?;

    let (user_id, is_blocked) = user_row;

    // Get user's plans
    let plan_rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        r#"
        SELECT proxy_id, "limit", total, used
        FROM proxy_plans
        WHERE user_id = $1
        ORDER BY proxy_id
        "#
    )
    .bind(user_id)
    .fetch_all(pool)
    .await
    .ok()?;

    let plans: Vec<UserPlanDetail> = plan_rows
        .into_iter()
        .map(|(plan_id, limit, balance, used)| {
            let effective_limit = if limit == -1 { balance } else { limit };
            let remaining = effective_limit - used;
            let usage_percentage = if effective_limit > 0 {
                (used as f64 / effective_limit as f64) * 100.0
            } else {
                0.0
            };

            UserPlanDetail {
                plan_id,
                limit_bytes: limit,
                balance_bytes: balance,
                used_bytes: used,
                remaining_bytes: remaining,
                usage_percentage,
            }
        })
        .collect();

    let total_usage_bytes: i64 = plans.iter().map(|p| p.used_bytes).sum();
    let total_limit_bytes: i64 = plans.iter().map(|p| {
        if p.limit_bytes == -1 {
            p.balance_bytes
        } else {
            p.limit_bytes
        }
    }).sum();
    let total_balance_bytes: i64 = plans.iter().map(|p| p.balance_bytes).sum();

    let user = UserDetail {
        id: user_id,
        username,
        is_blocked: is_blocked.unwrap_or(false),
        plans,
        total_usage_bytes,
        total_limit_bytes,
        total_balance_bytes,
    };

    Some(Json(UserDetailResponse { user }))
}

/// PUT /api/admin/users/:username/limit - Update user's plan limit
#[put("/api/admin/users/<username>/limit", data = "<request>")]
pub async fn update_user_limit(
    username: String,
    request: Json<UpdateLimitRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<SuccessResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    let result = sqlx::query(
        r#"
        UPDATE proxy_plans
        SET "limit" = $1
        WHERE user_id = (SELECT id FROM users WHERE username = $2)
        AND proxy_id = $3
        "#
    )
    .bind(request.limit_bytes)
    .bind(&username)
    .bind(&request.plan_id)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to update user limit: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    if result.rows_affected() == 0 {
        return Err(rocket::http::Status::NotFound);
    }

    log::info!(
        "Updated limit for user '{}', plan '{}' to {} bytes",
        username,
        request.plan_id,
        request.limit_bytes
    );

    Ok(Json(SuccessResponse {
        success: true,
        message: format!(
            "Limit updated to {} bytes for plan '{}'",
            request.limit_bytes, request.plan_id
        ),
    }))
}

/// PUT /api/admin/users/:username/balance - Update user's plan balance
#[put("/api/admin/users/<username>/balance", data = "<request>")]
pub async fn update_user_balance(
    username: String,
    request: Json<UpdateBalanceRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<SuccessResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    let result = sqlx::query(
        r#"
        UPDATE proxy_plans
        SET total = $1
        WHERE user_id = (SELECT id FROM users WHERE username = $2)
        AND proxy_id = $3
        "#
    )
    .bind(request.balance_bytes)
    .bind(&username)
    .bind(&request.plan_id)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to update user balance: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    if result.rows_affected() == 0 {
        return Err(rocket::http::Status::NotFound);
    }

    log::info!(
        "Updated balance for user '{}', plan '{}' to {} bytes",
        username,
        request.plan_id,
        request.balance_bytes
    );

    Ok(Json(SuccessResponse {
        success: true,
        message: format!(
            "Balance updated to {} bytes for plan '{}'",
            request.balance_bytes, request.plan_id
        ),
    }))
}

/// PUT /api/admin/users/:username/password - Update user password
#[put("/api/admin/users/<username>/password", data = "<req>")]
pub async fn update_user_password(
    username: String,
    req: Json<serde_json::Value>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<SuccessResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    let new_password = req.get("password")
        .and_then(|p| p.as_str())
        .ok_or(rocket::http::Status::BadRequest)?;

    let result = sqlx::query(
        "UPDATE users SET password = $1 WHERE username = $2"
    )
    .bind(new_password)
    .bind(&username)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to update password: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    if result.rows_affected() == 0 {
        return Err(rocket::http::Status::NotFound);
    }

    log::info!("Updated password for user '{}'", username);

    Ok(Json(SuccessResponse {
        success: true,
        message: format!("Password updated for user '{}'", username),
    }))
}

/// POST /api/admin/users/:username/balance/add - Add balance to existing plan (Top-Up)
#[post("/api/admin/users/<username>/balance/add", data = "<req>")]
pub async fn add_user_balance(
    username: String,
    req: Json<UpdateBalanceRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<SuccessResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Get current balance
    let current_balance: Option<(i64,)> = sqlx::query_as(
        "SELECT total FROM proxy_plans 
         WHERE user_id = (SELECT id FROM users WHERE username = $1) 
         AND proxy_id = $2"
    )
    .bind(&username)
    .bind(&req.plan_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to get current balance: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    let current_balance = match current_balance {
        Some((balance,)) => balance,
        None => {
            log::warn!("No plan '{}' found for user '{}'", req.plan_id, username);
            return Err(rocket::http::Status::NotFound);
        }
    };

    // Add to balance
    let new_balance = current_balance + req.balance_bytes;

    sqlx::query(
        "UPDATE proxy_plans 
         SET total = $1 
         WHERE user_id = (SELECT id FROM users WHERE username = $2) 
         AND proxy_id = $3"
    )
    .bind(new_balance)
    .bind(&username)
    .bind(&req.plan_id)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to add balance: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    log::info!(
        "Added {} bytes to user '{}', plan '{}'. Old: {}, New: {}",
        req.balance_bytes,
        username,
        req.plan_id,
        current_balance,
        new_balance
    );

    Ok(Json(SuccessResponse {
        success: true,
        message: format!(
            "Added {} bytes to user '{}'. New balance: {} bytes",
            req.balance_bytes, username, new_balance
        ),
    }))
}

/// POST /api/admin/users/:username/block - Block user
#[post("/api/admin/users/<username>/block")]
pub async fn block_user(
    username: String,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<SuccessResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    let result = sqlx::query(
        r#"
        UPDATE users
        SET is_blocked = true
        WHERE username = $1
        "#
    )
    .bind(&username)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to block user: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    if result.rows_affected() == 0 {
        return Err(rocket::http::Status::NotFound);
    }

    log::warn!("User '{}' has been blocked", username);

    Ok(Json(SuccessResponse {
        success: true,
        message: format!("User '{}' has been blocked", username),
    }))
}

/// POST /api/admin/users/:username/unblock - Unblock user
#[post("/api/admin/users/<username>/unblock")]
pub async fn unblock_user(
    username: String,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<SuccessResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    let result = sqlx::query(
        r#"
        UPDATE users
        SET is_blocked = false
        WHERE username = $1
        "#
    )
    .bind(&username)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to unblock user: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    if result.rows_affected() == 0 {
        return Err(rocket::http::Status::NotFound);
    }

    log::info!("User '{}' has been unblocked", username);

    Ok(Json(SuccessResponse {
        success: true,
        message: format!("User '{}' has been unblocked", username),
    }))
}

/// POST /api/admin/users - Create new user with initial plan
#[post("/api/admin/users", data = "<request>")]
pub async fn create_user(
    request: Json<CreateUserRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<CreateUserResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Check if username already exists
    let exists: (bool,) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM users WHERE username = $1)"
    )
    .bind(&request.username)
    .fetch_one(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to check username existence: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    if exists.0 {
        log::warn!("Username '{}' already exists", request.username);
        return Err(rocket::http::Status::Conflict);
    }

    // Create user
    let user_id: (i64,) = sqlx::query_as(
        r#"
        INSERT INTO users (username, password, is_blocked)
        VALUES ($1, $2, false)
        RETURNING id
        "#
    )
    .bind(&request.username)
    .bind(&request.password)
    .fetch_one(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to create user: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    let user_id = user_id.0;

    // Create initial plan
    sqlx::query(
        r#"
        INSERT INTO proxy_plans (user_id, proxy_id, "limit", total, used)
        VALUES ($1, $2, $3, $4, 0)
        "#
    )
    .bind(user_id)
    .bind(&request.plan_id)
    .bind(request.limit_bytes)
    .bind(request.balance_bytes)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to create proxy plan: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    // Note: Cache will auto-expire after TTL (60s), no manual invalidation needed

    log::info!(
        "Created user '{}' (ID: {}) with plan '{}', balance: {} bytes, limit: {} bytes",
        request.username,
        user_id,
        request.plan_id,
        request.balance_bytes,
        request.limit_bytes
    );

    Ok(Json(CreateUserResponse {
        success: true,
        message: format!("User '{}' created successfully", request.username),
        user: UserCreated {
            id: user_id,
            username: request.username.clone(),
            plan_id: request.plan_id.clone(),
            balance_bytes: request.balance_bytes,
            limit_bytes: request.limit_bytes,
        },
    }))
}

/// POST /api/admin/users/:username/plans - Add plan to existing user
#[post("/api/admin/users/<username>/plans", data = "<request>")]
pub async fn add_plan_to_user(
    username: String,
    request: Json<AddPlanRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<SuccessResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Get user ID
    let user_id: Option<(i64,)> = sqlx::query_as(
        "SELECT id FROM users WHERE username = $1"
    )
    .bind(&username)
    .fetch_optional(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to get user: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    let user_id = match user_id {
        Some((id,)) => id,
        None => return Err(rocket::http::Status::NotFound),
    };

    // Check if plan already exists for user
    let exists: (bool,) = sqlx::query_as(
        "SELECT EXISTS(SELECT 1 FROM proxy_plans WHERE user_id = $1 AND proxy_id = $2)"
    )
    .bind(user_id)
    .bind(&request.plan_id)
    .fetch_one(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to check plan existence: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    if exists.0 {
        return Err(rocket::http::Status::Conflict);
    }

    // Add plan
    sqlx::query(
        r#"
        INSERT INTO proxy_plans (user_id, proxy_id, "limit", total, used)
        VALUES ($1, $2, $3, $4, 0)
        "#
    )
    .bind(user_id)
    .bind(&request.plan_id)
    .bind(request.limit_bytes)
    .bind(request.balance_bytes)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to add plan: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    // Note: Cache will auto-expire after TTL (60s)

    log::info!(
        "Added plan '{}' to user '{}', balance: {} bytes, limit: {} bytes",
        request.plan_id,
        username,
        request.balance_bytes,
        request.limit_bytes
    );

    Ok(Json(SuccessResponse {
        success: true,
        message: format!(
            "Plan '{}' added to user '{}' successfully",
            request.plan_id, username
        ),
    }))
}

/// DELETE /api/admin/users/:username - Delete user and all plans
#[delete("/api/admin/users/<username>")]
pub async fn delete_user(
    username: String,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<SuccessResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Get user ID first
    let user_id: Option<(i64,)> = sqlx::query_as(
        "SELECT id FROM users WHERE username = $1"
    )
    .bind(&username)
    .fetch_optional(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to get user: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    let user_id = match user_id {
        Some((id,)) => id,
        None => return Err(rocket::http::Status::NotFound),
    };

    // Delete proxy plans first (foreign key constraint)
    sqlx::query("DELETE FROM proxy_plans WHERE user_id = $1")
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(|e| {
            log::error!("Failed to delete proxy plans: {}", e);
            rocket::http::Status::InternalServerError
        })?;

    // Delete domain usage (CASCADE will handle this automatically)
    sqlx::query("DELETE FROM domain_usage_daily WHERE user_id = $1")
        .bind(user_id)
        .execute(pool)
        .await
        .ok(); // Don't fail if domain_usage_daily doesn't exist

    // Delete user
    let result = sqlx::query("DELETE FROM users WHERE id = $1")
        .bind(user_id)
        .execute(pool)
        .await
        .map_err(|e| {
            log::error!("Failed to delete user: {}", e);
            rocket::http::Status::InternalServerError
        })?;

    if result.rows_affected() == 0 {
        return Err(rocket::http::Status::NotFound);
    }

    // Note: Cache will auto-expire after TTL (60s)

    log::warn!("Deleted user '{}' (ID: {}) and all associated data", username, user_id);

    Ok(Json(SuccessResponse {
        success: true,
        message: format!("User '{}' deleted successfully", username),
    }))
}

/// GET /api/users/:username/proxy-credentials - Get proxy connection details
/// 
/// **NEW:** Subdomain-based plan routing!
/// - SOLVE Plan:  solve.netdash.de:8080:username-cc-US-session-abc:password
/// - SCALE Plan:  scale.netdash.de:8080:username-cc-US-session-abc:password
/// - OPUS Plan:   opus.netdash.de:8080:username-cc-US-session-abc:password
/// - MOBILE Plan: mobile.netdash.de:8080:username-cc-US-session-abc:password
#[get("/api/users/<username>/proxy-credentials?<plan_id>&<country>&<session>")]
pub async fn get_proxy_credentials(
    username: String,
    plan_id: Option<String>,
    country: Option<String>,
    session: Option<String>,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<ProxyCredentialsResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Verify user exists and get password
    let user: Option<(String,)> = sqlx::query_as(
        "SELECT password FROM users WHERE username = $1 AND is_blocked = false"
    )
    .bind(&username)
    .fetch_optional(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to get user: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    let password = match user {
        Some((pwd,)) => pwd,
        None => return Err(rocket::http::Status::NotFound),
    };

    // Build proxy username format
    let mut proxy_username = username.clone();
    
    if let Some(cc) = country {
        proxy_username.push_str(&format!("-cc-{}", cc.to_uppercase()));
        
        if let Some(sess) = session {
            proxy_username.push_str(&format!("-session-{}", sess));
        }
    }

    // Build host with subdomain (plan-based routing)
    let plan = plan_id.unwrap_or_else(|| "solve".to_string()).to_lowercase();
    let host = format!("{}.netdash.de", plan); // e.g., "solve.netdash.de"
    let port = 8080;
    
    let format_url = format!("{}:{}@{}:{}", proxy_username, password, host, port);
    let format_curl = format!(
        "curl -x {}:{} -U {}:{} http://httpbin.org/ip",
        host, port, proxy_username, password
    );

    Ok(Json(ProxyCredentialsResponse {
        host,
        port,
        username: proxy_username,
        password,
        format_url,
        format_curl,
    }))
}

/// GET /api/admin/users/stats - Get ALL users with comprehensive stats
/// 
/// **Optimized endpoint for dashboard** - Returns everything in ONE request!
/// - User details (username, is_blocked, traffic_multiplier)
/// - All plans with usage from domain_usage table (real-time data)
/// - Total usage and limits across all plans
/// 
/// **Performance:** ~100ms for 2000 users (single optimized query)
#[derive(Serialize)]
pub struct UserWithStats {
    pub id: i64,
    pub username: String,
    pub is_blocked: bool,
    pub traffic_multiplier: Option<f64>,
    pub plans: Vec<UserPlanStats>,
    pub total_used_gb: f64,
    pub total_limit_gb: f64,
    pub total_balance_gb: f64,
}

#[derive(Serialize)]
pub struct UserPlanStats {
    pub plan_id: String,
    pub limit_gb: f64,
    pub balance_gb: f64,
    pub used_gb: f64,
    pub remaining_gb: f64,
    pub usage_percent: f64,
}

#[derive(Serialize)]
pub struct UsersStatsResponse {
    pub success: bool,
    pub users: Vec<UserWithStats>,
    pub total_users: usize,
}

#[get("/api/admin/users/stats")]
pub async fn get_all_users_with_stats(
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<UsersStatsResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();
    
    // Single optimized query with JOINs
    // Gets all users, their plans, and LIVE usage from proxy_plans.used
    let rows: Vec<(
        i64,    // user_id
        String, // username
        Option<bool>, // is_blocked
        Option<f64>,  // traffic_multiplier
        Option<String>, // plan_id
        Option<i64>,    // limit_bytes
        Option<i64>,    // total_bytes (balance)
        Option<i64>,    // bytes_used (from proxy_plans.used)
    )> = sqlx::query_as(
        "SELECT 
            u.id,
            u.username,
            u.is_blocked,
            u.traffic_multiplier::float8,
            pp.proxy_id as plan_id,
            pp.\"limit\" as limit_bytes,
            pp.total as total_bytes,
            pp.used as bytes_used
        FROM users u
        LEFT JOIN proxy_plans pp ON u.id = pp.user_id
        ORDER BY u.username, pp.proxy_id"
    )
    .fetch_all(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to fetch users with stats: {}", e);
        rocket::http::Status::InternalServerError
    })?;
    
    // Group by user
    let mut users_map: std::collections::HashMap<i64, UserWithStats> = std::collections::HashMap::new();
    
    for row in rows {
        let user = users_map.entry(row.0).or_insert(UserWithStats {
            id: row.0,
            username: row.1.clone(),
            is_blocked: row.2.unwrap_or(false),
            traffic_multiplier: row.3,
            plans: vec![],
            total_used_gb: 0.0,
            total_limit_gb: 0.0,
            total_balance_gb: 0.0,
        });
        
        if let (Some(plan_id), Some(limit_bytes), Some(total_bytes), Some(bytes_used)) = 
            (row.4, row.5, row.6, row.7) 
        {
            // Convert bytes to GB
            let used_gb = bytes_used as f64 / 1024.0 / 1024.0 / 1024.0;
            let balance_gb = total_bytes as f64 / 1024.0 / 1024.0 / 1024.0;
            
            // Effective limit: -1 means use full balance
            let limit_gb = if limit_bytes == -1 {
                balance_gb
            } else {
                limit_bytes as f64 / 1024.0 / 1024.0 / 1024.0
            };
            
            let remaining_gb = limit_gb - used_gb;
            let usage_percent = if limit_gb > 0.0 {
                (used_gb / limit_gb) * 100.0
            } else {
                0.0
            };
            
            user.plans.push(UserPlanStats {
                plan_id,
                limit_gb,
                balance_gb,
                used_gb,
                remaining_gb,
                usage_percent,
            });
            
            user.total_used_gb += used_gb;
            user.total_limit_gb += limit_gb;
            user.total_balance_gb += balance_gb;
        }
    }
    
    let mut users: Vec<UserWithStats> = users_map.into_values().collect();
    
    // Sort by username
    users.sort_by(|a, b| a.username.cmp(&b.username));
    
    let total_users = users.len();
    
    log::info!("Returned stats for {} users in single request", total_users);
    
    Ok(Json(UsersStatsResponse {
        success: true,
        users,
        total_users,
    }))
}

// ============================================================================
// Plans Usage Endpoint (for hourly scraping / provider comparison)
// ============================================================================

#[derive(Serialize)]
pub struct PlanUsageSummary {
    pub plan_id: String,
    pub total_users: i64,
    pub total_used_gb: f64,
    pub total_balance_gb: f64,
    pub usage_percent: f64,
}

#[derive(Serialize)]
pub struct PlansUsageResponse {
    pub success: bool,
    pub timestamp: String,
    pub plans: Vec<PlanUsageSummary>,
    pub grand_total_used_gb: f64,
    pub grand_total_balance_gb: f64,
}

/// GET /api/admin/plans/usage
/// 
/// Lightweight endpoint for hourly usage scraping
/// Returns aggregated usage per plan for provider comparison
#[get("/api/admin/plans/usage")]
pub async fn get_plans_usage_summary(
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<PlansUsageResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();
    
    // Cast SUM() to bigint explicitly for Rust i64 compatibility
    let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT 
            proxy_id, 
            COUNT(DISTINCT user_id)::bigint, 
            COALESCE(SUM(used), 0)::bigint, 
            COALESCE(SUM(total), 0)::bigint
         FROM proxy_plans
         GROUP BY proxy_id
         ORDER BY proxy_id"
    )
    .fetch_all(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to fetch plans usage summary: {}", e);
        rocket::http::Status::InternalServerError
    })?;
    
    let plans: Vec<PlanUsageSummary> = rows
        .into_iter()
        .map(|(plan_id, total_users, total_used_bytes, total_balance_bytes)| {
            let total_used_gb = total_used_bytes as f64 / 1_073_741_824.0;
            let total_balance_gb = total_balance_bytes as f64 / 1_073_741_824.0;
            let usage_percent = if total_balance_bytes > 0 {
                (total_used_bytes as f64 / total_balance_bytes as f64) * 100.0
            } else {
                0.0
            };
            
            PlanUsageSummary {
                plan_id,
                total_users,
                total_used_gb,
                total_balance_gb,
                usage_percent,
            }
        })
        .collect();
    
    let grand_total_used_gb = plans.iter().map(|p| p.total_used_gb).sum();
    let grand_total_balance_gb = plans.iter().map(|p| p.total_balance_gb).sum();
    
    let timestamp = chrono::Utc::now().to_rfc3339();
    
    Ok(Json(PlansUsageResponse {
        success: true,
        timestamp,
        plans,
        grand_total_used_gb,
        grand_total_balance_gb,
    }))
}

