use rocket::{get, post, put, serde::json::Json, State};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};

use crate::{
    api::auth::ApiKey,
    cache_manager::CacheManager,
    data::PostgreSQLDataManager,
    models::plan::Plan,
};

#[derive(Serialize)]
pub struct PlansResponse {
    plans: Vec<Plan>,
    total: usize,
}

#[derive(Serialize)]
pub struct PlanResponse {
    plan: Plan,
}

#[derive(Deserialize)]
pub struct CreatePlanRequest {
    id: String,
    name: String,
    session_ttl_seconds: i32,
    description: Option<String>,
    provider_weights: HashMap<String, f64>, // provider_id -> weight
}

#[derive(Deserialize)]
pub struct UpdatePlanRequest {
    name: Option<String>,
    session_ttl_seconds: Option<i32>,
    description: Option<String>,
    provider_weights: Option<HashMap<String, f64>>,
}

/// GET /api/admin/plans - List all plans
#[get("/api/admin/plans")]
pub async fn list_plans(
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Json<PlansResponse> {
    let pool = data_manager.get_pool();
    let plans = Plan::load_all(pool).await.unwrap_or_default();
    let total = plans.len();

    Json(PlansResponse { plans, total })
}

/// GET /api/admin/plans/:id - Get plan details
#[get("/api/admin/plans/<plan_id>")]
pub async fn get_plan(
    plan_id: String,
    _auth: ApiKey,
    cache_manager: &State<Arc<CacheManager>>,
) -> Option<Json<PlanResponse>> {
    let plan = cache_manager.get_plan(&plan_id).await?;
    Some(Json(PlanResponse { plan }))
}

/// POST /api/admin/plans?reload=true - Create new plan
#[post("/api/admin/plans?<reload>", data = "<request>")]
pub async fn create_plan(
    reload: Option<bool>,
    request: Json<CreatePlanRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
    cache_manager: &State<Arc<CacheManager>>,
) -> Result<Json<PlanResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Insert plan
    sqlx::query(
        r#"
        INSERT INTO plans (id, name, session_ttl_seconds, description)
        VALUES ($1, $2, $3, $4)
        "#
    )
    .bind(&request.id)
    .bind(&request.name)
    .bind(request.session_ttl_seconds)
    .bind(&request.description)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to create plan: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    // Insert provider weights
    for (provider_id, weight) in &request.provider_weights {
        sqlx::query(
            r#"
            INSERT INTO plan_providers (plan_id, provider_id, weight)
            VALUES ($1, $2, $3)
            "#
        )
        .bind(&request.id)
        .bind(provider_id)
        .bind(weight)
        .execute(pool)
        .await
        .map_err(|e| {
            log::error!("Failed to add provider to plan: {}", e);
            rocket::http::Status::InternalServerError
        })?;
    }

    log::info!("Created plan '{}'", request.id);

    // Optional auto-reload
    if reload.unwrap_or(false) {
        cache_manager
            .load_from_db(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to reload config after plan creation: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        log::info!("Config reloaded after creating plan '{}'", request.id);
    }

    // Return created plan
    let plan = Plan {
        id: request.id.clone(),
        name: request.name.clone(),
        session_ttl_seconds: request.session_ttl_seconds,
        description: request.description.clone(),
        provider_weights: request.provider_weights.clone(),
    };

    Ok(Json(PlanResponse { plan }))
}

/// PUT /api/admin/plans/:id?reload=true - Update plan
#[put("/api/admin/plans/<plan_id>?<reload>", data = "<request>")]
pub async fn update_plan(
    plan_id: String,
    reload: Option<bool>,
    request: Json<UpdatePlanRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
    cache_manager: &State<Arc<CacheManager>>,
) -> Result<Json<PlanResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Build dynamic UPDATE query
    let mut updates = Vec::new();
    let mut bind_idx = 1;

    if request.name.is_some() {
        updates.push(format!("name = ${}", bind_idx));
        bind_idx += 1;
    }
    if request.session_ttl_seconds.is_some() {
        updates.push(format!("session_ttl_seconds = ${}", bind_idx));
        bind_idx += 1;
    }
    if request.description.is_some() {
        updates.push(format!("description = ${}", bind_idx));
        bind_idx += 1;
    }
    updates.push("updated_at = NOW()".to_string());

    if !updates.is_empty() {
        let query_str = format!(
            "UPDATE plans SET {} WHERE id = ${}",
            updates.join(", "),
            bind_idx
        );

        let mut query = sqlx::query(&query_str);

        if let Some(name) = &request.name {
            query = query.bind(name);
        }
        if let Some(ttl) = request.session_ttl_seconds {
            query = query.bind(ttl);
        }
        if let Some(desc) = &request.description {
            query = query.bind(desc);
        }
        query = query.bind(&plan_id);

        query.execute(pool).await.map_err(|e| {
            log::error!("Failed to update plan: {}", e);
            rocket::http::Status::InternalServerError
        })?;
    }

    // Update provider weights if provided
    if let Some(weights) = &request.provider_weights {
        // Delete existing
        sqlx::query("DELETE FROM plan_providers WHERE plan_id = $1")
            .bind(&plan_id)
            .execute(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to delete plan providers: {}", e);
                rocket::http::Status::InternalServerError
            })?;

        // Insert new
        for (provider_id, weight) in weights {
            sqlx::query(
                "INSERT INTO plan_providers (plan_id, provider_id, weight) VALUES ($1, $2, $3)"
            )
            .bind(&plan_id)
            .bind(provider_id)
            .bind(weight)
            .execute(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to add provider to plan: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        }
    }

    log::info!("Updated plan '{}'", plan_id);

    // Optional auto-reload
    if reload.unwrap_or(false) {
        cache_manager
            .load_from_db(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to reload config after plan update: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        log::info!("Config reloaded after updating plan '{}'", plan_id);
    }

    // Load and return updated plan
    let plans = Plan::load_all(pool).await.unwrap_or_default();
    let plan = plans
        .into_iter()
        .find(|p| p.id == plan_id)
        .ok_or(rocket::http::Status::NotFound)?;

    Ok(Json(PlanResponse { plan }))
}

