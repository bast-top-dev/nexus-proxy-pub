use std::sync::Arc;

use rocket::get;
use rocket::{State, serde::json::Json};

use crate::api::admin::AdminToken;
use crate::{
    config::ProxyConfig,
    data::{DataManager, PostgreSQLDataManager, User},
};

#[get("/user/<username>")]
pub async fn route(
    _admin_token: AdminToken,
    _config: &State<Arc<ProxyConfig>>,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
    username: &str,
) -> Json<User> {
    log::info!("Received request to user endpoint for user: {}", username);

    // TODO: Handle errors properly
    let user = data_manager.get_user(username).await.unwrap();
    Json(user)
}
