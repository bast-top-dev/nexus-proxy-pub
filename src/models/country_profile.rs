use rand::Rng;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CountryProfile {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub targets: Vec<CountryTarget>, // target countries with weights
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CountryTarget {
    pub country_code: String,
    pub weight: f64,
}

impl CountryProfile {
    /// Load all country profiles from database with their targets
    pub async fn load_all(pool: &PgPool) -> Result<Vec<CountryProfile>, sqlx::Error> {
        // First, get all profiles
        let profiles: Vec<CountryProfileRow> = sqlx::query_as(
            r#"
            SELECT id, name, description
            FROM country_profiles
            ORDER BY id
            "#
        )
        .fetch_all(pool)
        .await?;

        // Then, get all targets
        let targets: Vec<CountryProfileTargetRow> = sqlx::query_as(
            r#"
            SELECT profile_id, target_country_code, weight
            FROM country_profile_targets
            ORDER BY profile_id, weight DESC
            "#
        )
        .fetch_all(pool)
        .await?;

        // Group targets by profile_id
        let mut targets_map: HashMap<String, Vec<CountryTarget>> = HashMap::new();
        for t in targets {
            targets_map
                .entry(t.profile_id)
                .or_insert_with(Vec::new)
                .push(CountryTarget {
                    country_code: t.target_country_code,
                    weight: t.weight,
                });
        }

        // Combine into CountryProfile structs
        let profiles: Vec<CountryProfile> = profiles
            .into_iter()
            .map(|p| CountryProfile {
                id: p.id.clone(),
                name: p.name,
                description: p.description,
                targets: targets_map.get(&p.id).cloned().unwrap_or_default(),
            })
            .collect();

        Ok(profiles)
    }

    /// Select a random target country based on weights
    pub fn select_random_country(&self) -> Option<String> {
        if self.targets.is_empty() {
            return None;
        }

        // Calculate total weight
        let total_weight: f64 = self.targets.iter().map(|t| t.weight).sum();
        if total_weight <= 0.0 {
            return None;
        }

        // Generate random value in range [0, total_weight)
        let mut rng = rand::rng();
        let mut random_value = rng.random_range(0.0..total_weight);

        // Select target based on weight
        for target in &self.targets {
            if random_value < target.weight {
                return Some(target.country_code.clone());
            }
            random_value -= target.weight;
        }

        // Fallback (should never reach here, but just in case)
        self.targets.first().map(|t| t.country_code.clone())
    }

    /// Get all target country codes
    pub fn get_target_countries(&self) -> Vec<String> {
        self.targets
            .iter()
            .map(|t| t.country_code.clone())
            .collect()
    }
    
    /// Select target country deterministically based on hash (for sticky sessions)
    pub fn select_by_hash(&self, hash: u64) -> Option<String> {
        if self.targets.is_empty() {
            return None;
        }

        // Calculate total weight
        let total_weight: f64 = self.targets.iter().map(|t| t.weight).sum();
        if total_weight <= 0.0 {
            return None;
        }

        // Convert hash to value in range [0, total_weight)
        let hash_value = (hash as f64 / u64::MAX as f64) * total_weight;

        // Select target based on weight (deterministic)
        let mut cumulative = 0.0;
        for target in &self.targets {
            cumulative += target.weight;
            if hash_value < cumulative {
                return Some(target.country_code.clone());
            }
        }

        // Fallback (should never reach here, but just in case)
        self.targets.last().map(|t| t.country_code.clone())
    }
}

// Helper structs for sqlx queries
#[derive(Debug, sqlx::FromRow)]
struct CountryProfileRow {
    id: String,
    name: String,
    description: Option<String>,
}

#[derive(Debug, sqlx::FromRow)]
struct CountryProfileTargetRow {
    profile_id: String,
    target_country_code: String,
    weight: f64,
}

