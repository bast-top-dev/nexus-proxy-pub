use crate::{cache_manager::CacheManager, data::PostgreSQLDataManager};
use rocket::{State, http::Status, post, serde::json::Json};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Serialize, Deserialize)]
pub struct ReloadResponse {
    success: bool,
    message: String,
    providers_loaded: usize,
    plans_loaded: usize,
    profiles_loaded: usize,
}

#[post("/api/admin/reload-config")]
pub async fn route(
    cache_manager: &State<Arc<CacheManager>>,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Result<Json<ReloadResponse>, Status> {
    log::info!("Hot-reload requested for configuration caches");

    // Load configuration
    if let Err(e) = cache_manager.load_from_db(data_manager.get_pool()).await {
        log::error!("Failed to reload configuration: {}", e);
        return Err(Status::InternalServerError);
    }

    // Get counts
    let providers = cache_manager.get_all_providers().await;
    let plans = cache_manager.get_all_plans().await;
    let profiles = cache_manager.get_country_profiles().await;
    
    let response = ReloadResponse {
        success: true,
        message: "Configuration reloaded successfully".to_string(),
        providers_loaded: providers.len(),
        plans_loaded: plans.len(),
        profiles_loaded: profiles.len(),
    };

    log::info!(
        "Configuration reloaded: {} providers, {} plans, {} profiles",
        response.providers_loaded,
        response.plans_loaded,
        response.profiles_loaded
    );

    Ok(Json(response))
}

