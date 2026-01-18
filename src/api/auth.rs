use rocket::{
    http::Status,
    request::{FromRequest, Outcome, Request},
};
use std::env;

/// API Key for admin endpoints
/// Usage: Add as parameter to any admin route: `_auth: ApiKey`
pub struct ApiKey;

#[rocket::async_trait]
impl<'r> FromRequest<'r> for ApiKey {
    type Error = ();

    async fn from_request(req: &'r Request<'_>) -> Outcome<Self, Self::Error> {
        // Get expected API key from environment variable
        let expected_key = match env::var("ADMIN_API_KEY") {
            Ok(key) => key,
            Err(_) => {
                log::warn!("ADMIN_API_KEY not set in environment");
                return Outcome::Error((Status::InternalServerError, ()));
            }
        };

        // Get Authorization header
        let auth_header = match req.headers().get_one("Authorization") {
            Some(header) => header,
            None => {
                log::warn!("Missing Authorization header");
                return Outcome::Error((Status::Unauthorized, ()));
            }
        };

        // Check Bearer token format
        let token = match auth_header.strip_prefix("Bearer ") {
            Some(t) => t,
            None => {
                log::warn!("Invalid Authorization header format (expected 'Bearer <token>')");
                return Outcome::Error((Status::Unauthorized, ()));
            }
        };

        // Validate token
        if token == expected_key {
            Outcome::Success(ApiKey)
        } else {
            log::warn!("Invalid API key provided");
            Outcome::Error((Status::Unauthorized, ()))
        }
    }
}

