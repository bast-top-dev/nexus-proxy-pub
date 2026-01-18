use rocket::{delete, get, post, put, serde::json::Json, State};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::{
    api::auth::ApiKey,
    cache_manager::CacheManager,
    data::PostgreSQLDataManager,
    models::provider::Provider,
};

#[derive(Serialize)]
pub struct ProvidersResponse {
    providers: Vec<Provider>,
    total: usize,
}

#[derive(Serialize)]
pub struct ProviderResponse {
    provider: Provider,
}

#[derive(Deserialize)]
pub struct CreateProviderRequest {
    id: String,
    name: String,
    upstream_addr: String,
    username_template: String,
    password_template: String,
    supported_countries: Vec<String>,
}

#[derive(Deserialize)]
pub struct UpdateProviderRequest {
    name: Option<String>,
    upstream_addr: Option<String>,
    username_template: Option<String>,
    password_template: Option<String>,
    is_healthy: Option<bool>,
    supported_countries: Option<Vec<String>>,
}

/// GET /api/admin/providers - List all providers
#[get("/api/admin/providers")]
pub async fn list_providers(
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Json<ProvidersResponse> {
    let pool = data_manager.get_pool();
    let providers = Provider::load_all(pool).await.unwrap_or_default();
    let total = providers.len();

    Json(ProvidersResponse { providers, total })
}

/// GET /api/admin/providers/:id - Get provider details
#[get("/api/admin/providers/<provider_id>")]
pub async fn get_provider(
    provider_id: String,
    _auth: ApiKey,
    cache_manager: &State<Arc<CacheManager>>,
) -> Option<Json<ProviderResponse>> {
    let provider = cache_manager.get_provider(&provider_id).await?;
    Some(Json(ProviderResponse { provider }))
}

/// POST /api/admin/providers?reload=true - Create new provider
#[post("/api/admin/providers?<reload>", data = "<request>")]
pub async fn create_provider(
    reload: Option<bool>,
    request: Json<CreateProviderRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
    cache_manager: &State<Arc<CacheManager>>,
) -> Result<Json<ProviderResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Insert provider
    sqlx::query(
        r#"
        INSERT INTO providers (id, name, upstream_addr, username_template, password_template, is_healthy)
        VALUES ($1, $2, $3, $4, $5, true)
        "#
    )
    .bind(&request.id)
    .bind(&request.name)
    .bind(&request.upstream_addr)
    .bind(&request.username_template)
    .bind(&request.password_template)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to create provider: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    // Insert supported countries
    for country in &request.supported_countries {
        sqlx::query(
            r#"
            INSERT INTO provider_countries (provider_id, country_code)
            VALUES ($1, $2)
            "#
        )
        .bind(&request.id)
        .bind(country)
        .execute(pool)
        .await
        .map_err(|e| {
            log::error!("Failed to add country to provider: {}", e);
            rocket::http::Status::InternalServerError
        })?;
    }

    log::info!("Created provider '{}'", request.id);

    // Optional auto-reload
    if reload.unwrap_or(false) {
        cache_manager
            .load_from_db(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to reload config after provider creation: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        log::info!("Config reloaded after creating provider '{}'", request.id);
    }

    // Return created provider
    let provider = Provider {
        id: request.id.clone(),
        name: request.name.clone(),
        upstream_addr: request.upstream_addr.clone(),
        username_template: request.username_template.clone(),
        password_template: request.password_template.clone(),
        is_healthy: true,
        supported_countries: request.supported_countries.clone(),
    };

    Ok(Json(ProviderResponse { provider }))
}

/// PUT /api/admin/providers/:id?reload=true - Update provider
#[put("/api/admin/providers/<provider_id>?<reload>", data = "<request>")]
pub async fn update_provider(
    provider_id: String,
    reload: Option<bool>,
    request: Json<UpdateProviderRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
    cache_manager: &State<Arc<CacheManager>>,
) -> Result<Json<ProviderResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Build dynamic UPDATE query
    let mut updates = Vec::new();
    let mut bind_idx = 1;

    if request.name.is_some() {
        updates.push(format!("name = ${}", bind_idx));
        bind_idx += 1;
    }
    if request.upstream_addr.is_some() {
        updates.push(format!("upstream_addr = ${}", bind_idx));
        bind_idx += 1;
    }
    if request.username_template.is_some() {
        updates.push(format!("username_template = ${}", bind_idx));
        bind_idx += 1;
    }
    if request.password_template.is_some() {
        updates.push(format!("password_template = ${}", bind_idx));
        bind_idx += 1;
    }
    if request.is_healthy.is_some() {
        updates.push(format!("is_healthy = ${}", bind_idx));
        bind_idx += 1;
    }
    updates.push("updated_at = NOW()".to_string());

    if updates.is_empty() {
        return Err(rocket::http::Status::BadRequest);
    }

    let query_str = format!(
        "UPDATE providers SET {} WHERE id = ${}",
        updates.join(", "),
        bind_idx
    );

    let mut query = sqlx::query(&query_str);

    if let Some(name) = &request.name {
        query = query.bind(name);
    }
    if let Some(addr) = &request.upstream_addr {
        query = query.bind(addr);
    }
    if let Some(template) = &request.username_template {
        query = query.bind(template);
    }
    if let Some(template) = &request.password_template {
        query = query.bind(template);
    }
    if let Some(healthy) = request.is_healthy {
        query = query.bind(healthy);
    }
    query = query.bind(&provider_id);

    query.execute(pool).await.map_err(|e| {
        log::error!("Failed to update provider: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    // Update supported countries if provided
    if let Some(countries) = &request.supported_countries {
        // Delete existing
        sqlx::query("DELETE FROM provider_countries WHERE provider_id = $1")
            .bind(&provider_id)
            .execute(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to delete provider countries: {}", e);
                rocket::http::Status::InternalServerError
            })?;

        // Insert new
        for country in countries {
            sqlx::query(
                "INSERT INTO provider_countries (provider_id, country_code) VALUES ($1, $2)"
            )
            .bind(&provider_id)
            .bind(country)
            .execute(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to add country to provider: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        }
    }

    log::info!("Updated provider '{}'", provider_id);

    // Optional auto-reload
    if reload.unwrap_or(false) {
        cache_manager
            .load_from_db(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to reload config after provider update: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        log::info!("Config reloaded after updating provider '{}'", provider_id);
    }

    // Load and return updated provider
    let providers = Provider::load_all(pool).await.unwrap_or_default();
    let provider = providers
        .into_iter()
        .find(|p| p.id == provider_id)
        .ok_or(rocket::http::Status::NotFound)?;

    Ok(Json(ProviderResponse { provider }))
}

/// DELETE /api/admin/providers/:id?reload=true - Delete provider
#[delete("/api/admin/providers/<provider_id>?<reload>")]
pub async fn delete_provider(
    provider_id: String,
    reload: Option<bool>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
    cache_manager: &State<Arc<CacheManager>>,
) -> Result<rocket::http::Status, rocket::http::Status> {
    let pool = data_manager.get_pool();

    let result = sqlx::query("DELETE FROM providers WHERE id = $1")
        .bind(&provider_id)
        .execute(pool)
        .await
        .map_err(|e| {
            log::error!("Failed to delete provider: {}", e);
            rocket::http::Status::InternalServerError
        })?;

    if result.rows_affected() == 0 {
        return Err(rocket::http::Status::NotFound);
    }

    log::info!("Deleted provider '{}'", provider_id);

    // Optional auto-reload
    if reload.unwrap_or(false) {
        cache_manager
            .load_from_db(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to reload config after provider deletion: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        log::info!("Config reloaded after deleting provider '{}'", provider_id);
    }

    Ok(rocket::http::Status::NoContent)
}

/// POST /api/admin/providers/:id/reload - Reload single provider from cache
#[post("/api/admin/providers/<provider_id>/reload")]
pub async fn reload_provider(
    provider_id: String,
    _auth: ApiKey,
    cache_manager: &State<Arc<CacheManager>>,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<ProviderResponse>, rocket::http::Status> {
    // Reload all providers (we don't have single-provider reload yet)
    cache_manager
        .load_from_db(data_manager.get_pool())
        .await
        .map_err(|e| {
            log::error!("Failed to reload provider cache: {}", e);
            rocket::http::Status::InternalServerError
        })?;

    // Get the specific provider
    let provider = cache_manager
        .get_provider(&provider_id)
        .await
        .ok_or(rocket::http::Status::NotFound)?;

    log::info!("Reloaded provider '{}'", provider_id);
    Ok(Json(ProviderResponse { provider }))
}

