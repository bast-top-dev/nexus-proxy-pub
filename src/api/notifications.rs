use rocket::{State, serde::json::Json, http::Status, get, post, delete};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use crate::data::PostgreSQLDataManager;
use super::auth::ApiKey;

#[derive(Serialize, Deserialize)]
pub struct Notification {
    pub id: i64,
    pub username: String,
    pub plan_id: String,
    pub notification_type: String,
    pub usage_percent: f64,
    pub bytes_used: i64,
    pub bytes_limit: i64,
    pub created_at: String,
    pub read_at: Option<String>,
    pub dismissed_at: Option<String>,
}

#[derive(Serialize)]
pub struct NotificationsResponse {
    pub notifications: Vec<Notification>,
    pub unread_count: i64,
}

/// GET /api/notifications/:username
/// Get all notifications for a user (optionally filter by unread)
#[get("/api/notifications/<username>?<unread>")]
pub async fn get_user_notifications(
    username: String,
    unread: Option<bool>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<NotificationsResponse>, Status> {
    let pool = data_manager.get_pool();
    
    let query = if unread.unwrap_or(false) {
        // Only unread
        "SELECT id, username, plan_id, notification_type, 
                usage_percent::float8, bytes_used, bytes_limit,
                created_at::text, read_at::text, dismissed_at::text
         FROM user_notifications
         WHERE username = $1 AND read_at IS NULL
         ORDER BY created_at DESC"
    } else {
        // All notifications
        "SELECT id, username, plan_id, notification_type, 
                usage_percent::float8, bytes_used, bytes_limit,
                created_at::text, read_at::text, dismissed_at::text
         FROM user_notifications
         WHERE username = $1
         ORDER BY created_at DESC
         LIMIT 50"
    };
    
    let rows: Vec<(i64, String, String, String, f64, i64, i64, String, Option<String>, Option<String>)> = 
        sqlx::query_as(query)
        .bind(&username)
        .fetch_all(pool)
        .await
        .map_err(|e| {
            log::error!("Failed to fetch notifications for user '{}': {}", username, e);
            Status::InternalServerError
        })?;
    
    let notifications: Vec<Notification> = rows
        .into_iter()
        .map(|(id, username, plan_id, notification_type, usage_percent, bytes_used, bytes_limit, created_at, read_at, dismissed_at)| {
            Notification {
                id,
                username,
                plan_id,
                notification_type,
                usage_percent,
                bytes_used,
                bytes_limit,
                created_at,
                read_at,
                dismissed_at,
            }
        })
        .collect();
    
    // Count unread
    let unread_count: (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM user_notifications WHERE username = $1 AND read_at IS NULL"
    )
    .bind(&username)
    .fetch_one(pool)
    .await
    .unwrap_or((0,));
    
    Ok(Json(NotificationsResponse {
        notifications,
        unread_count: unread_count.0,
    }))
}

/// POST /api/notifications/:id/read
/// Mark a notification as read
#[post("/api/notifications/<id>/read")]
pub async fn mark_notification_read(
    id: i64,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<serde_json::Value>, Status> {
    let pool = data_manager.get_pool();
    
    sqlx::query(
        "UPDATE user_notifications SET read_at = NOW() WHERE id = $1"
    )
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to mark notification {} as read: {}", id, e);
        Status::InternalServerError
    })?;
    
    Ok(Json(serde_json::json!({ "success": true })))
}

/// POST /api/notifications/:id/dismiss
/// Dismiss a notification
#[post("/api/notifications/<id>/dismiss")]
pub async fn dismiss_notification(
    id: i64,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<serde_json::Value>, Status> {
    let pool = data_manager.get_pool();
    
    sqlx::query(
        "UPDATE user_notifications SET dismissed_at = NOW() WHERE id = $1"
    )
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to dismiss notification {}: {}", id, e);
        Status::InternalServerError
    })?;
    
    Ok(Json(serde_json::json!({ "success": true })))
}

/// DELETE /api/notifications/:id
/// Delete a notification
#[delete("/api/notifications/<id>")]
pub async fn delete_notification(
    id: i64,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<serde_json::Value>, Status> {
    let pool = data_manager.get_pool();
    
    sqlx::query(
        "DELETE FROM user_notifications WHERE id = $1"
    )
    .bind(id)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to delete notification {}: {}", id, e);
        Status::InternalServerError
    })?;
    
    Ok(Json(serde_json::json!({ "success": true })))
}

#[derive(Serialize)]
pub struct PendingNotification {
    pub id: i32,
    pub username: String,
    pub plan_id: String,
    pub notification_type: String,
    pub usage_percent: f64,
    pub bytes_used: i64,
    pub bytes_limit: i64,
    pub created_at: String,
}

#[derive(Serialize)]
pub struct PendingNotificationsResponse {
    pub notifications: Vec<PendingNotification>,
    pub count: usize,
}

/// GET /api/admin/notifications/pending
/// Get all pending (undelivered) notifications for delivery system
/// Dashboard backend can poll this to send Discord/Email notifications
#[get("/api/admin/notifications/pending")]
pub async fn get_pending_notifications(
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<PendingNotificationsResponse>, Status> {
    let pool = data_manager.get_pool();
    
    // Get all active notifications that haven't been delivered yet
    let rows: Vec<(i32, String, String, String, f64, i64, i64, String)> = sqlx::query_as(
        "SELECT id, username, plan_id, notification_type, 
                usage_percent::float8, bytes_used, bytes_limit, created_at::text
         FROM user_notifications
         WHERE is_active = true 
           AND read_at IS NULL
           AND dismissed_at IS NULL
         ORDER BY created_at DESC"
    )
    .fetch_all(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to fetch pending notifications: {}", e);
        Status::InternalServerError
    })?;
    
    let notifications: Vec<PendingNotification> = rows
        .into_iter()
        .map(|(id, username, plan_id, notification_type, usage_percent, bytes_used, bytes_limit, created_at)| {
            PendingNotification {
                id,
                username,
                plan_id,
                notification_type,
                usage_percent,
                bytes_used,
                bytes_limit,
                created_at,
            }
        })
        .collect();
    
    let count = notifications.len();
    
    Ok(Json(PendingNotificationsResponse {
        notifications,
        count,
    }))
}

#[derive(Deserialize)]
pub struct MarkDeliveredRequest {
    pub notification_ids: Vec<i32>,
}

/// POST /api/admin/notifications/mark-delivered
/// Mark notifications as delivered (after sending Discord/Email)
#[post("/api/admin/notifications/mark-delivered", data = "<request>")]
pub async fn mark_notifications_delivered(
    request: Json<MarkDeliveredRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<serde_json::Value>, Status> {
    let pool = data_manager.get_pool();
    
    if request.notification_ids.is_empty() {
        return Ok(Json(serde_json::json!({ 
            "success": true,
            "marked": 0 
        })));
    }
    
    // Mark as read (delivered)
    let result = sqlx::query(
        "UPDATE user_notifications 
         SET read_at = NOW() 
         WHERE id = ANY($1)"
    )
    .bind(&request.notification_ids)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to mark notifications as delivered: {}", e);
        Status::InternalServerError
    })?;
    
    log::info!("📬 Marked {} notifications as delivered", result.rows_affected());
    
    Ok(Json(serde_json::json!({ 
        "success": true,
        "marked": result.rows_affected()
    })))
}

