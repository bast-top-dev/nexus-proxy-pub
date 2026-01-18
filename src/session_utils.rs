use base64::{Engine, prelude::BASE64_STANDARD};

use crate::text_utils::random_string;

pub const SESSION_ID_SIZE: usize = 8;

#[derive(Debug)]
pub struct Session {
    pub username: String,
    pub password: String,
    pub plan_id: Option<String>,
    pub session_id: Option<String>,
    pub ttl: Option<u32>,  // Session TTL in minutes (user-specified)
    pub country_code: String,
}

pub fn parse_session_from_header(data: &str) -> Result<Session, &'static str> {
    if !data.starts_with("Basic ") {
        return Err("Invalid session header prefix");
    }

    let data = data.trim_start_matches("Basic ").trim();
    let decoded = String::from_utf8(
        BASE64_STANDARD
            .decode(data)
            .map_err(|_| "Invalid base64 encoding")?,
    )
    .map_err(|_| "Invalid UTF-8 in session data")?;
    let decoded_pieces = decoded.split(':').collect::<Vec<&str>>();
    let username = decoded_pieces.get(0).ok_or("Missing username")?.to_string();
    let password = decoded_pieces.get(1).ok_or("Missing password")?.to_string();

    let parts = username.split('-').collect::<Vec<&str>>();
    if parts.len() % 2 == 0 {
        return Err("Invalid session format");
    }

    let username = parts[0].to_string();
    let mut country_code = String::with_capacity(2);
    let mut session_id = None;
    let mut ttl = None;

    for pair in parts[1..].chunks(2) {
        if pair[0] == "cc" {
            country_code = pair[1].to_string();
        } else if pair[0] == "session" {
            session_id = Some(pair[1].to_string());
        } else if pair[0] == "ttl" {
            // Parse TTL in minutes (user-specified session lifetime)
            if let Ok(ttl_minutes) = pair[1].parse::<u32>() {
                ttl = Some(ttl_minutes);
            }
        }
    }

    Ok(Session {
        username,
        password,
        plan_id: None, // Plan will be determined by listening port
        session_id,
        ttl,
        country_code,
    })
}

pub fn format_session(data: &str, session: &Session) -> String {
    data.replace(
        "{SESSION}",
        session
            .session_id
            .as_deref()
            .unwrap_or(&random_session_id()),
    )
    .replace("{COUNTRY}", &session.country_code)
}

pub fn random_session_id() -> String {
    random_string(SESSION_ID_SIZE)
}

/// Normalize country codes for provider lookup
/// UK → GB (most providers use ISO standard GB)
/// GB → GB (unchanged)
/// All others → unchanged
pub fn normalize_country_code(country: &str) -> String {
    match country.to_uppercase().as_str() {
        "UK" => "GB".to_string(),
        other => other.to_string(),
    }
}

/// Map country code to provider-specific format
/// NetNut: Always UK (they use "UK" instead of ISO standard "GB")
/// All others: Always GB (ISO standard)
pub fn map_country_code_for_provider(country: &str, provider_id: &str) -> String {
    let normalized = country.to_uppercase();
    
    // Only apply mapping for UK/GB
    if normalized != "UK" && normalized != "GB" {
        return normalized;
    }
    
    // Provider-specific mapping
    match provider_id {
        "netnut" => "UK".to_string(),
        "iproyal" | "iproyal_mobile" | "brightdata" | "flashproxy" => "GB".to_string(),
        _ => normalized, // Default: unchanged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_session_static() {
        let session =
            parse_session_from_header("Basic VVNFUk5BTUUtY2MtREUtc2Vzc2lvbi1TRVNTSU9OOlBBU1NXT1JE");
        assert!(session.is_ok());
        let session = session.unwrap();

        assert_eq!(session.username, "USERNAME");
        assert_eq!(session.password, "PASSWORD");
        assert_eq!(session.session_id, Some("SESSION".to_string()));
        assert_eq!(session.country_code, "DE");
    }

    #[test]
    fn test_parse_session_rotating() {
        let session = parse_session_from_header("Basic VVNFUk5BTUUtY2MtREU6UEFTU1dPUkQ=");
        assert!(session.is_ok());
        let session = session.unwrap();

        assert_eq!(session.username, "USERNAME");
        assert_eq!(session.password, "PASSWORD");
        assert_eq!(session.session_id, None);
        assert_eq!(session.country_code, "DE");
    }

    #[test]
    fn test_parse_session_no_header_prefix() {
        let session = parse_session_from_header("VVNFUk5BTUUtY2MtREU6UEFTU1dPUkQ=");
        assert!(session.is_err());
    }

    #[test]
    fn test_parse_session_invalid_base64() {
        let session = parse_session_from_header("Basic !@#$%^&*()");
        assert!(session.is_err());
    }

    #[test]
    fn test_parse_session_invalid_value_format() {
        let session = parse_session_from_header("Basic VVNFUk5BTUUtY2MtREU=");
        assert!(session.is_err());
    }

    #[test]
    fn test_parse_session_no_username_and_password() {
        let session = parse_session_from_header("Basic ");
        assert!(session.is_err());
    }

    #[test]
    fn test_format_session_static() {
        let session = Session {
            username: "testuser".to_string(),
            password: "testpass".to_string(),
            plan_id: None,
            session_id: Some("testsession".to_string()),
            ttl: None,
            country_code: "US".to_string(),
        };
        let formatted = format_session("username-cc-{COUNTRY}-session-{SESSION}", &session);
        assert_eq!(formatted, "username-cc-US-session-testsession");
    }

    #[test]
    fn test_format_session_static_no_session() {
        let session = Session {
            username: "testuser".to_string(),
            password: "testpass".to_string(),
            plan_id: None,
            session_id: None,
            ttl: None,
            country_code: "US".to_string(),
        };
        let formatted = format_session("username-cc-{COUNTRY}-session-{SESSION}", &session);
        assert_eq!(formatted.len(), 31); // Length of "username-cc-US-session-XXXXXXXX"
    }

    #[test]
    fn test_format_session_rotating() {
        let session = Session {
            username: "testuser".to_string(),
            password: "testpass".to_string(),
            plan_id: None,
            session_id: None,
            ttl: None,
            country_code: "US".to_string(),
        };
        let formatted = format_session("username-cc-{COUNTRY}", &session);
        assert_eq!(formatted, "username-cc-US");
    }

    #[test]
    fn test_parse_session_with_ttl() {
        let session = parse_session_from_header("Basic dXNlci1jYy1VUy1zZXNzaW9uLWFiYzEyMy10dGwtMzYwMDpwYXNz");
        assert!(session.is_ok());
        let session = session.unwrap();
        
        assert_eq!(session.username, "user");
        assert_eq!(session.country_code, "US");
        assert_eq!(session.session_id, Some("abc123".to_string()));
        assert_eq!(session.ttl, Some(3600));
    }
}
