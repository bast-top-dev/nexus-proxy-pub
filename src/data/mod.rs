pub mod postgresql;
pub mod user;

pub use postgresql::PostgreSQLDataManager;
pub use user::User;

use thiserror::Error;

pub trait DataManager {
    async fn get_user(&self, username: &str) -> Result<User, DataError>;
    async fn increment_user_usage(
        &self,
        username: &str,
        plan_id: &str,
        bytes: usize,
    ) -> Result<(), DataError>;
    async fn increment_domain_usage(
        &self,
        username: &str,
        plan_id: &str,
        domain: &str,
        bytes: usize,
    ) -> Result<(), DataError>;

    async fn get_users(&self) -> Result<Vec<User>, DataError>;
}

#[derive(Error, Debug)]
pub enum DataError {
    #[error("Data manager is not connected")]
    NotConnected,
    #[error("User not found")]
    UserNotFound,
    #[error("Database error: {0}")]
    DatabaseError(String),
}
