use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provider {
    pub id: String,
    pub name: String,
    pub upstream_addr: String,
    pub username_template: String,
    pub password_template: String,
    pub is_healthy: bool,
    pub supported_countries: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ProviderCountry {
    pub provider_id: String,
    pub country_code: String,
}

impl Provider {
    /// Load all providers from database with their supported countries
    pub async fn load_all(pool: &PgPool) -> Result<Vec<Provider>, sqlx::Error> {
        // First, get all providers
        let providers: Vec<ProviderRow> = sqlx::query_as(
            r#"
            SELECT id, name, upstream_addr, username_template, password_template, is_healthy
            FROM providers
            ORDER BY id
            "#
        )
        .fetch_all(pool)
        .await?;

        // Then, get all provider_countries
        let countries: Vec<ProviderCountryRow> = sqlx::query_as(
            r#"
            SELECT provider_id, country_code
            FROM provider_countries
            ORDER BY provider_id
            "#
        )
        .fetch_all(pool)
        .await?;

        // Group countries by provider_id
        let mut countries_map: HashMap<String, Vec<String>> = HashMap::new();
        for pc in countries {
            countries_map
                .entry(pc.provider_id)
                .or_insert_with(Vec::new)
                .push(pc.country_code);
        }

        // Combine into Provider structs
        let providers: Vec<Provider> = providers
            .into_iter()
            .map(|p| Provider {
                id: p.id.clone(),
                name: p.name,
                upstream_addr: p.upstream_addr,
                username_template: p.username_template,
                password_template: p.password_template,
                is_healthy: p.is_healthy,
                supported_countries: countries_map.get(&p.id).cloned().unwrap_or_default(),
            })
            .collect();

        Ok(providers)
    }

    /// Update provider health status
    pub async fn update_health(
        pool: &PgPool,
        provider_id: &str,
        is_healthy: bool,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            UPDATE providers
            SET is_healthy = $1, updated_at = NOW()
            WHERE id = $2
            "#
        )
        .bind(is_healthy)
        .bind(provider_id)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Log health check result to history
    pub async fn log_health_check(
        pool: &PgPool,
        provider_id: &str,
        is_healthy: bool,
        response_time_ms: i64,
    ) -> Result<(), sqlx::Error> {
        sqlx::query(
            r#"
            INSERT INTO provider_health_history (provider_id, is_healthy, response_time_ms)
            VALUES ($1, $2, $3)
            "#
        )
        .bind(provider_id)
        .bind(is_healthy)
        .bind(response_time_ms)
        .execute(pool)
        .await?;
        Ok(())
    }

    /// Check if provider supports a given country code
    pub fn supports_country(&self, country_code: &str) -> bool {
        self.supported_countries.contains(&country_code.to_string())
    }

    /// Format username template with session data
    pub fn format_username(&self, country: &str, session: &str) -> String {
        self.username_template
            .replace("{COUNTRY}", country)
            .replace("{SESSION}", session)
    }

    /// Format password template with session data
    pub fn format_password(&self, country: &str, session: &str) -> String {
        self.password_template
            .replace("{COUNTRY}", country)
            .replace("{SESSION}", session)
    }
}

// Helper structs for sqlx queries
#[derive(Debug, sqlx::FromRow)]
struct ProviderRow {
    id: String,
    name: String,
    upstream_addr: String,
    username_template: String,
    password_template: String,
    is_healthy: bool,
}

#[derive(Debug, sqlx::FromRow)]
struct ProviderCountryRow {
    provider_id: String,
    country_code: String,
}

