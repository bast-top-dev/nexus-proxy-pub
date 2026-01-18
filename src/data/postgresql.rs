use sqlx::{Error, Pool, Postgres, postgres::PgPoolOptions};

use crate::data::user::ProxyPlan;

use super::{DataError, DataManager, User};

pub struct PostgreSQLDataManager {
    connection_string: String,
    pool: Option<Pool<Postgres>>,
}

impl PostgreSQLDataManager {
    pub fn new(connection_string: String) -> Self {
        PostgreSQLDataManager {
            connection_string,
            pool: None,
        }
    }

    pub async fn connect(&mut self) -> Result<(), Error> {
        let pool = PgPoolOptions::new()
            .max_connections(200)  // CRITICAL: High limit for ticket drop spikes
            .min_connections(10)   // Keep more connections warm
            .acquire_timeout(std::time::Duration::from_secs(10))  // Longer timeout for bursts
            .idle_timeout(std::time::Duration::from_secs(300))  // Keep connections alive 5min
            .max_lifetime(std::time::Duration::from_secs(1800))  // Recycle after 30min
            .connect(&self.connection_string)
            .await?;
        self.pool = Some(pool);
        Ok(())
    }

    /// Get access to the underlying connection pool
    pub fn get_pool(&self) -> &Pool<Postgres> {
        self.pool.as_ref().expect("Database not connected")
    }

    async fn get_plans_for_user_id(&self, user_id: i64) -> Result<Vec<ProxyPlan>, DataError> {
        let rows: Vec<(i64, i64, String, i64, i64, i64)> =
            sqlx::query_as("SELECT * FROM proxy_plans WHERE user_id = $1")
                .bind(user_id)
                .fetch_all(self.pool.as_ref().unwrap())
                .await
                .map_err(|e| match e {
                    Error::RowNotFound => DataError::UserNotFound,
                    _ => DataError::DatabaseError(e.to_string()),
                })?;
        Ok(rows
            .into_iter()
            .map(|row| ProxyPlan {
                proxy_id: row.2,
                limit: row.3,
                total: row.4,
                used: row.5,
            })
            .collect())
    }

}

impl DataManager for PostgreSQLDataManager {
    async fn get_user(&self, username: &str) -> Result<User, DataError> {
        if self.pool.is_none() {
            return Err(DataError::NotConnected);
        }

        let row: (i64, String, String, Option<bool>, Option<f64>) = sqlx::query_as("SELECT id, username, password, is_blocked, traffic_multiplier::float8 FROM users WHERE username = $1")
            .bind(username)
            .fetch_one(self.pool.as_ref().unwrap())
            .await
            .map_err(|e| match e {
                Error::RowNotFound => DataError::UserNotFound,
                _ => DataError::DatabaseError(e.to_string()),
            })?;

        let plans = self.get_plans_for_user_id(row.0).await?;
        Ok(User {
            id: row.0,
            username: row.1,
            password: row.2,
            is_blocked: row.3.unwrap_or(false),
            traffic_multiplier: row.4, // TMS
            plans,
        })
    }

    async fn increment_user_usage(
        &self,
        username: &str,
        plan_id: &str,
        bytes: usize,
    ) -> Result<(), DataError> {
        if self.pool.is_none() {
            return Err(DataError::NotConnected);
        }

        let result = sqlx::query("UPDATE proxy_plans SET used = used + $1 WHERE user_id = (SELECT id FROM users WHERE username = $2) AND proxy_id = $3")
            .bind(bytes as i64)
            .bind(username)
            .bind(plan_id)
            .execute(self.pool.as_ref().unwrap())
            .await;

        match result {
            Ok(_) => Ok(()),
            Err(e) => Err(DataError::DatabaseError(e.to_string())),
        }
    }

    async fn increment_domain_usage(
        &self,
        username: &str,
        plan_id: &str,
        domain: &str,
        bytes: usize,
    ) -> Result<(), DataError> {
        if self.pool.is_none() {
            return Err(DataError::NotConnected);
        }

        // Upsert: Insert or update if exists for TODAY
        let result = sqlx::query(
            r#"
            INSERT INTO domain_usage_daily (user_id, plan_id, domain, usage_date, bytes_used, request_count)
            VALUES ((SELECT id FROM users WHERE username = $1), $2, $3, CURRENT_DATE, $4, 1)
            ON CONFLICT (user_id, plan_id, domain, usage_date)
            DO UPDATE SET
                bytes_used = domain_usage_daily.bytes_used + EXCLUDED.bytes_used,
                request_count = domain_usage_daily.request_count + 1
            "#
        )
        .bind(username)
        .bind(plan_id)
        .bind(domain)
        .bind(bytes as i64)
        .execute(self.pool.as_ref().unwrap())
        .await;

        match result {
            Ok(_) => Ok(()),
            Err(e) => Err(DataError::DatabaseError(e.to_string())),
        }
    }

    async fn get_users(&self) -> Result<Vec<User>, DataError> {
        if self.pool.is_none() {
            return Err(DataError::NotConnected);
        }

        let rows: Vec<(i64, String, String, Option<bool>, Option<f64>)> = sqlx::query_as("SELECT id, username, password, is_blocked, traffic_multiplier::float8 FROM users")
            .fetch_all(self.pool.as_ref().unwrap())
            .await
            .map_err(|e| DataError::DatabaseError(e.to_string()))?;

        let mut users = Vec::new();
        for row in rows {
            let plans = self.get_plans_for_user_id(row.0).await?;
            users.push(User {
                id: row.0,
                username: row.1,
                password: row.2,
                is_blocked: row.3.unwrap_or(false),
                traffic_multiplier: row.4, // TMS
                plans,
            });
        }
        Ok(users)
    }
}
