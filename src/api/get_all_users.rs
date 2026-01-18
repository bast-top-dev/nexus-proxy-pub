use std::sync::Arc;

use rocket::get;
use rocket::{State, serde::json::Json};

use crate::api::admin::AdminToken;
use crate::{
    config::ProxyConfig,
    data::{DataManager, PostgreSQLDataManager, User},
};

#[get("/user")]
pub async fn route(
    _admin_token: AdminToken,
    _config: &State<Arc<ProxyConfig>>,
    data_manager: &State<Arc<PostgreSQLDataManager>>,
) -> Json<Vec<User>> {
    log::info!("Received request to all users endpoint");

    // TODO: Handle errors properly
    let users = data_manager.get_users().await.unwrap();
    Json(users)
}
