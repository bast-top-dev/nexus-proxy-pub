use rocket::{delete, get, post, put, serde::json::Json, State};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

use crate::{
    api::auth::ApiKey,
    cache_manager::CacheManager,
    data::PostgreSQLDataManager,
    models::country_profile::{CountryProfile, CountryTarget},
};

#[derive(Serialize)]
pub struct CountryProfilesResponse {
    profiles: Vec<CountryProfile>,
    total: usize,
}

#[derive(Serialize)]
pub struct CountryProfileResponse {
    profile: CountryProfile,
}

#[derive(Deserialize)]
pub struct CreateCountryProfileRequest {
    id: String,
    name: String,
    description: Option<String>,
    targets: Vec<CountryTargetRequest>,
}

#[derive(Deserialize)]
pub struct CountryTargetRequest {
    country_code: String,
    weight: f64,
}

#[derive(Deserialize)]
pub struct UpdateCountryProfileRequest {
    name: Option<String>,
    description: Option<String>,
    targets: Option<Vec<CountryTargetRequest>>,
}

/// GET /api/admin/country-profiles - List all country profiles
#[get("/api/admin/country-profiles")]
pub async fn list_country_profiles(
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Json<CountryProfilesResponse> {
    let pool = data_manager.get_pool();
    let profiles = CountryProfile::load_all(pool).await.unwrap_or_default();
    let total = profiles.len();

    Json(CountryProfilesResponse { profiles, total })
}

/// GET /api/admin/country-profiles/:id - Get country profile details
#[get("/api/admin/country-profiles/<profile_id>")]
pub async fn get_country_profile(
    profile_id: String,
    _auth: ApiKey,
    cache_manager: &State<Arc<CacheManager>>,
) -> Option<Json<CountryProfileResponse>> {
    let profile = cache_manager.get_country_profile(&profile_id).await?;
    Some(Json(CountryProfileResponse { profile }))
}

/// POST /api/admin/country-profiles?reload=true - Create new country profile
#[post("/api/admin/country-profiles?<reload>", data = "<request>")]
pub async fn create_country_profile(
    reload: Option<bool>,
    request: Json<CreateCountryProfileRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
    cache_manager: &State<Arc<CacheManager>>,
) -> Result<Json<CountryProfileResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Insert profile
    sqlx::query(
        r#"
        INSERT INTO country_profiles (id, name, description)
        VALUES ($1, $2, $3)
        "#
    )
    .bind(&request.id)
    .bind(&request.name)
    .bind(&request.description)
    .execute(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to create country profile: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    // Insert targets
    for target in &request.targets {
        sqlx::query(
            r#"
            INSERT INTO country_profile_targets (profile_id, target_country_code, weight)
            VALUES ($1, $2, $3)
            "#
        )
        .bind(&request.id)
        .bind(&target.country_code)
        .bind(target.weight)
        .execute(pool)
        .await
        .map_err(|e| {
            log::error!("Failed to add target to country profile: {}", e);
            rocket::http::Status::InternalServerError
        })?;
    }

    log::info!("Created country profile '{}'", request.id);

    // Optional auto-reload
    if reload.unwrap_or(false) {
        cache_manager
            .load_from_db(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to reload config after country profile creation: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        log::info!("Config reloaded after creating country profile '{}'", request.id);
    }

    // Return created profile
    let profile = CountryProfile {
        id: request.id.clone(),
        name: request.name.clone(),
        description: request.description.clone(),
        targets: request
            .targets
            .iter()
            .map(|t| CountryTarget {
                country_code: t.country_code.clone(),
                weight: t.weight,
            })
            .collect(),
    };

    Ok(Json(CountryProfileResponse { profile }))
}

/// PUT /api/admin/country-profiles/:id?reload=true - Update country profile
#[put("/api/admin/country-profiles/<profile_id>?<reload>", data = "<request>")]
pub async fn update_country_profile(
    profile_id: String,
    reload: Option<bool>,
    request: Json<UpdateCountryProfileRequest>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
    cache_manager: &State<Arc<CacheManager>>,
) -> Result<Json<CountryProfileResponse>, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Build dynamic UPDATE query
    let mut updates = Vec::new();
    let mut bind_idx = 1;

    if request.name.is_some() {
        updates.push(format!("name = ${}", bind_idx));
        bind_idx += 1;
    }
    if request.description.is_some() {
        updates.push(format!("description = ${}", bind_idx));
        bind_idx += 1;
    }
    updates.push("updated_at = NOW()".to_string());

    if !updates.is_empty() {
        let query_str = format!(
            "UPDATE country_profiles SET {} WHERE id = ${}",
            updates.join(", "),
            bind_idx
        );

        let mut query = sqlx::query(&query_str);

        if let Some(name) = &request.name {
            query = query.bind(name);
        }
        if let Some(desc) = &request.description {
            query = query.bind(desc);
        }
        query = query.bind(&profile_id);

        query.execute(pool).await.map_err(|e| {
            log::error!("Failed to update country profile: {}", e);
            rocket::http::Status::InternalServerError
        })?;
    }

    // Update targets if provided
    if let Some(targets) = &request.targets {
        // Delete existing
        sqlx::query("DELETE FROM country_profile_targets WHERE profile_id = $1")
            .bind(&profile_id)
            .execute(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to delete country profile targets: {}", e);
                rocket::http::Status::InternalServerError
            })?;

        // Insert new
        for target in targets {
            sqlx::query(
                "INSERT INTO country_profile_targets (profile_id, target_country_code, weight) VALUES ($1, $2, $3)"
            )
            .bind(&profile_id)
            .bind(&target.country_code)
            .bind(target.weight)
            .execute(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to add target to country profile: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        }
    }

    log::info!("Updated country profile '{}'", profile_id);

    // Optional auto-reload
    if reload.unwrap_or(false) {
        cache_manager
            .load_from_db(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to reload config after country profile update: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        log::info!("Config reloaded after updating country profile '{}'", profile_id);
    }

    // Load and return updated profile
    let profiles = CountryProfile::load_all(pool).await.unwrap_or_default();
    let profile = profiles
        .into_iter()
        .find(|p| p.id == profile_id)
        .ok_or(rocket::http::Status::NotFound)?;

    Ok(Json(CountryProfileResponse { profile }))
}

/// DELETE /api/admin/country-profiles/:id?reload=true - Delete country profile
#[delete("/api/admin/country-profiles/<profile_id>?<reload>")]
pub async fn delete_country_profile(
    profile_id: String,
    reload: Option<bool>,
    _auth: ApiKey,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
    cache_manager: &State<Arc<CacheManager>>,
) -> Result<rocket::http::Status, rocket::http::Status> {
    let pool = data_manager.get_pool();

    // Check if profile exists
    let exists: Option<(String,)> = sqlx::query_as(
        "SELECT id FROM country_profiles WHERE id = $1"
    )
    .bind(&profile_id)
    .fetch_optional(pool)
    .await
    .map_err(|e| {
        log::error!("Failed to check country profile existence: {}", e);
        rocket::http::Status::InternalServerError
    })?;

    if exists.is_none() {
        log::warn!("Country profile '{}' not found for deletion", profile_id);
        return Err(rocket::http::Status::NotFound);
    }

    // Delete profile (targets will be deleted automatically via CASCADE)
    sqlx::query("DELETE FROM country_profiles WHERE id = $1")
        .bind(&profile_id)
        .execute(pool)
        .await
        .map_err(|e| {
            log::error!("Failed to delete country profile: {}", e);
            rocket::http::Status::InternalServerError
        })?;

    log::info!("Deleted country profile '{}'", profile_id);

    // Optional auto-reload
    if reload.unwrap_or(false) {
        cache_manager
            .load_from_db(pool)
            .await
            .map_err(|e| {
                log::error!("Failed to reload config after country profile deletion: {}", e);
                rocket::http::Status::InternalServerError
            })?;
        log::info!("Config reloaded after deleting country profile '{}'", profile_id);
    }

    Ok(rocket::http::Status::NoContent)
}

