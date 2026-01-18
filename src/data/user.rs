use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug)]
pub struct User {
    pub id: i64,
    pub username: String,
    pub password: String,
    pub is_blocked: bool,
    pub traffic_multiplier: Option<f64>, // TMS: NULL = global default (1.0)
    pub plans: Vec<ProxyPlan>,
}

#[derive(Serialize, Deserialize, Debug)]
pub struct ProxyPlan {
    pub proxy_id: String,
    pub limit: i64,
    pub total: i64,
    pub used: i64,
}
