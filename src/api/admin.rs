use std::sync::Arc;

use rocket::{
    Request,
    http::Status,
    request::{FromRequest, Outcome},
};

use crate::config::ProxyConfig;

pub struct AdminToken;

#[rocket::async_trait]
impl<'r> FromRequest<'r> for AdminToken {
    type Error = ();

    async fn from_request(req: &'r Request<'_>) -> Outcome<Self, Self::Error> {
        // Get config state
        let config = match req.rocket().state::<Arc<ProxyConfig>>() {
            Some(cfg) => cfg,
            None => return Outcome::Error((Status::InternalServerError, ())),
        };

        // Get Authorization header
        let header = req.headers().get_one("Authorization");
        if let Some(header) = header {
            if let Some(provided_token) = header.strip_prefix("Bearer ") {
                if provided_token == "admin_token" {
                    return Outcome::Success(AdminToken);
                }
            }
        }

        Outcome::Error((Status::Unauthorized, ()))
    }
}
