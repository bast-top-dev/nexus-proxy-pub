use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub id: String,
    pub name: String,
    pub session_ttl_seconds: i32,
    pub description: Option<String>,
    pub provider_weights: HashMap<String, f64>, // provider_id -> weight
}

impl Plan {
    /// Load all plans from database with their provider weights
    pub async fn load_all(pool: &PgPool) -> Result<Vec<Plan>, sqlx::Error> {
        // First, get all plans
        let plans: Vec<PlanRow> = sqlx::query_as(
            r#"
            SELECT id, name, session_ttl_seconds, description
            FROM plans
            ORDER BY id
            "#
        )
        .fetch_all(pool)
        .await?;

        // Then, get all plan_providers
        let plan_providers: Vec<PlanProviderRow> = sqlx::query_as(
            r#"
            SELECT plan_id, provider_id, weight
            FROM plan_providers
            ORDER BY plan_id
            "#
        )
        .fetch_all(pool)
        .await?;

        // Group provider_weights by plan_id
        let mut weights_map: HashMap<String, HashMap<String, f64>> = HashMap::new();
        for pp in plan_providers {
            weights_map
                .entry(pp.plan_id)
                .or_insert_with(HashMap::new)
                .insert(pp.provider_id, pp.weight);
        }

        // Combine into Plan structs
        let plans: Vec<Plan> = plans
            .into_iter()
            .map(|p| Plan {
                id: p.id.clone(),
                name: p.name,
                session_ttl_seconds: p.session_ttl_seconds,
                description: p.description,
                provider_weights: weights_map.get(&p.id).cloned().unwrap_or_default(),
            })
            .collect();

        Ok(plans)
    }

    /// Get session TTL in seconds
    pub fn get_session_ttl(&self) -> i32 {
        self.session_ttl_seconds
    }

    /// Get provider IDs for this plan
    pub fn get_provider_ids(&self) -> Vec<String> {
        self.provider_weights.keys().cloned().collect()
    }

    /// Get weight for a specific provider
    pub fn get_provider_weight(&self, provider_id: &str) -> f64 {
        *self.provider_weights.get(provider_id).unwrap_or(&0.0)
    }
}

// Helper structs for sqlx queries
#[derive(Debug, sqlx::FromRow)]
struct PlanRow {
    id: String,
    name: String,
    session_ttl_seconds: i32,
    description: Option<String>,
}

#[derive(Debug, sqlx::FromRow)]
struct PlanProviderRow {
    plan_id: String,
    provider_id: String,
    weight: f64,
}

