use crate::models::{CountryProfile, Plan, Provider};
use rand::Rng;
use sqlx::PgPool;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;

/// Central cache manager for all configuration data
#[derive(Clone)]
pub struct CacheManager {
    providers: Arc<RwLock<HashMap<String, Provider>>>,
    plans: Arc<RwLock<HashMap<String, Plan>>>,
    country_profiles: Arc<RwLock<HashMap<String, CountryProfile>>>,
}

impl CacheManager {
    /// Create a new empty cache manager
    pub fn new() -> Self {
        Self {
            providers: Arc::new(RwLock::new(HashMap::new())),
            plans: Arc::new(RwLock::new(HashMap::new())),
            country_profiles: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    /// Load all data from database into caches
    pub async fn load_from_db(&self, pool: &PgPool) -> Result<(), Box<dyn std::error::Error>> {
        log::info!("Loading configuration from database...");

        // Load providers
        let providers = Provider::load_all(pool).await?;
        let mut provider_cache = self.providers.write().await;
        provider_cache.clear();
        for provider in providers {
            log::info!(
                "Loaded provider '{}' ({}) with {} countries",
                provider.id,
                provider.name,
                provider.supported_countries.len()
            );
            provider_cache.insert(provider.id.clone(), provider);
        }
        drop(provider_cache);

        // Load plans
        let plans = Plan::load_all(pool).await?;
        let mut plan_cache = self.plans.write().await;
        plan_cache.clear();
        for plan in plans {
            log::info!(
                "Loaded plan '{}' ({}) with {} providers, TTL: {}s",
                plan.id,
                plan.name,
                plan.provider_weights.len(),
                plan.session_ttl_seconds
            );
            plan_cache.insert(plan.id.clone(), plan);
        }
        drop(plan_cache);

        // Load country profiles
        let profiles = CountryProfile::load_all(pool).await?;
        let mut profile_cache = self.country_profiles.write().await;
        profile_cache.clear();
        for profile in profiles {
            log::info!(
                "Loaded country profile '{}' ({}) with {} targets",
                profile.id,
                profile.name,
                profile.targets.len()
            );
            profile_cache.insert(profile.id.clone(), profile);
        }
        drop(profile_cache);

        log::info!("Configuration loaded successfully");
        Ok(())
    }

    /// Get a provider by ID
    pub async fn get_provider(&self, provider_id: &str) -> Option<Provider> {
        let cache = self.providers.read().await;
        cache.get(provider_id).cloned()
    }

    /// Get all providers
    pub async fn get_all_providers(&self) -> Vec<Provider> {
        let cache = self.providers.read().await;
        cache.values().cloned().collect()
    }

    /// Get a plan by ID
    pub async fn get_plan(&self, plan_id: &str) -> Option<Plan> {
        let cache = self.plans.read().await;
        cache.get(plan_id).cloned()
    }

    /// Get all plans
    pub async fn get_all_plans(&self) -> Vec<Plan> {
        let cache = self.plans.read().await;
        cache.values().cloned().collect()
    }

    /// Get a country profile by ID
    pub async fn get_country_profile(&self, profile_id: &str) -> Option<CountryProfile> {
        let cache = self.country_profiles.read().await;
        cache.get(profile_id).cloned()
    }

    /// Resolve a country code (real or profile) to a real country code
    /// If it's a profile (e.g., "EU"), randomly select from targets
    /// If it's a real country code, return as-is
    pub async fn resolve_country(&self, country_code: &str) -> String {
        // Check if it's a country profile
        let profile_cache = self.country_profiles.read().await;
        if let Some(profile) = profile_cache.get(country_code) {
            if let Some(resolved) = profile.select_random_country() {
                log::debug!(
                    "Resolved country profile '{}' to '{}'",
                    country_code,
                    resolved
                );
                return resolved;
            }
        }
        drop(profile_cache);

        // Not a profile, return as-is
        country_code.to_string()
    }

    /// Select a provider for a given plan and country
    /// Returns (provider_id, upstream_addr, username_template, password_template) or None
    /// Optimized version without cloning entire Provider structs
    pub async fn select_provider(
        &self,
        plan_id: &str,
        country_code: &str,
    ) -> Option<(String, String, String, String)> {
        // Hold both locks simultaneously to avoid multiple acquires
        let plan_cache = self.plans.read().await;
        let provider_cache = self.providers.read().await;
        
        let plan = match plan_cache.get(plan_id) {
            Some(p) => p,
            None => {
                log::error!("DEBUG: Plan '{}' not found in cache", plan_id);
                return None;
            }
        };
        
        // DEBUG: Log what we're searching for
        log::debug!(
            "DEBUG select_provider: plan={} country={} provider_weights={:?}",
            plan_id,
            country_code,
            plan.provider_weights.keys().collect::<Vec<_>>()
        );
        
        // Collect candidate provider IDs with weights (no cloning yet)
        let mut candidates: Vec<(&str, f64)> = Vec::new();
        for (provider_id, weight) in &plan.provider_weights {
            if let Some(provider) = provider_cache.get(provider_id) {
                let supports = provider.supports_country(country_code);
                log::debug!(
                    "DEBUG: Provider '{}' - is_healthy={}, supports_country({})={}, countries={}",
                    provider_id,
                    provider.is_healthy,
                    country_code,
                    supports,
                    provider.supported_countries.len()
                );
                if provider.is_healthy && supports {
                    candidates.push((provider_id.as_str(), *weight));
                }
            } else {
                log::warn!("DEBUG: Provider '{}' not found in cache!", provider_id);
            }
        }

        if candidates.is_empty() {
            log::warn!(
                "DEBUG: No candidates for plan={} country={}. Provider cache size={}",
                plan_id,
                country_code,
                provider_cache.len()
            );
            return None;
        }

        // Weighted random selection (only IDs, no heavy cloning)
        let total_weight: f64 = candidates.iter().map(|(_, w)| w).sum();
        let mut rng = rand::thread_rng();
        let mut random_value = rng.gen_range(0.0..total_weight);

        for (provider_id, weight) in candidates {
            if random_value < weight {
                // Only now, clone the minimal required data
                let provider = provider_cache.get(provider_id)?;
                return Some((
                    provider_id.to_string(),
                    provider.upstream_addr.clone(),
                    provider.username_template.clone(),
                    provider.password_template.clone(),
                ));
            }
            random_value -= weight;
        }

        None
    }

    /// Select a provider deterministically based on a hash (for sticky sessions)
    /// Uses consistent hashing to map a session_id to a provider
    /// Returns (provider_id, upstream_addr, username_template, password_template) or None
    pub async fn select_provider_by_hash(
        &self,
        plan_id: &str,
        country_code: &str,
        hash: u64,
    ) -> Option<(String, String, String, String)> {
        // Hold both locks simultaneously to avoid multiple acquires
        let plan_cache = self.plans.read().await;
        let provider_cache = self.providers.read().await;
        
        let plan = plan_cache.get(plan_id)?;
        
        // Collect candidate provider IDs with weights (no cloning yet)
        let mut candidates: Vec<(&str, f64)> = Vec::new();
        for (provider_id, weight) in &plan.provider_weights {
            if let Some(provider) = provider_cache.get(provider_id) {
                if provider.is_healthy && provider.supports_country(country_code) {
                    candidates.push((provider_id.as_str(), *weight));
                }
            }
        }

        if candidates.is_empty() {
            return None;
        }

        // Consistent hashing: Use hash to deterministically select provider
        // We convert weighted providers into a ring where each provider gets a proportional range
        let total_weight: f64 = candidates.iter().map(|(_, w)| w).sum();
        let normalized_hash = (hash % (total_weight * 1000.0) as u64) as f64 / 1000.0;
        let mut cumulative_weight = 0.0;

        for (provider_id, weight) in candidates {
            cumulative_weight += weight;
            if normalized_hash < cumulative_weight {
                // Only now, clone the minimal required data
                let provider = provider_cache.get(provider_id)?;
                return Some((
                    provider_id.to_string(),
                    provider.upstream_addr.clone(),
                    provider.username_template.clone(),
                    provider.password_template.clone(),
                ));
            }
        }

        // Fallback (shouldn't happen due to normalization)
        None
    }

    /// Get session TTL for a plan
    pub async fn get_session_ttl(&self, plan_id: &str) -> i32 {
        let cache = self.plans.read().await;
        cache
            .get(plan_id)
            .map(|p| p.session_ttl_seconds)
            .unwrap_or(3600) // Default 1 hour
    }

    /// Get all plans (for session manager)
    pub async fn get_plans(&self) -> tokio::sync::RwLockReadGuard<'_, std::collections::HashMap<String, crate::models::plan::Plan>> {
        self.plans.read().await
    }
    
    /// Get all country profiles (for session manager)
    pub async fn get_country_profiles(&self) -> tokio::sync::RwLockReadGuard<'_, std::collections::HashMap<String, crate::models::country_profile::CountryProfile>> {
        self.country_profiles.read().await
    }
}

impl Default for CacheManager {
    fn default() -> Self {
        Self::new()
    }
}

