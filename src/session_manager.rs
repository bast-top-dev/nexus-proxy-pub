use crate::cache_manager::CacheManager;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Session manager handles deterministic session routing (stateless, zero storage)
/// 
/// Key features:
/// - Sticky sessions: Same session_id → same provider + same country
/// - Rotating sessions: No session_id → random provider + random country
/// - Deterministic: Hash-based routing, no DB/RAM storage needed
/// - Supports virtual countries (e.g., "EU") with consistent resolution
pub struct SessionManager {
    cache_manager: Arc<CacheManager>,
}

impl SessionManager {
    /// Create a new session manager
    pub fn new(cache_manager: Arc<CacheManager>) -> Self {
        Self { cache_manager }
    }

    /// Main entry point: Deterministic session routing
    ///
    /// Returns: (provider_id, upstream_addr, username_template, password_template, upstream_session_id, resolved_country)
    pub async fn get_or_create_session(
        &self,
        _user_id: i64, // Not used in stateless mode
        username: &str,
        plan_id: &str,
        country_or_profile: &str,
        client_session_id: Option<&str>,
    ) -> Result<(String, String, String, String, String, String), Box<dyn std::error::Error>> {
        
        // 1. Resolve country (deterministic if session_id provided)
        let resolved_country = self.resolve_country_deterministic(
            country_or_profile,
            client_session_id,
        ).await?;
        
        // 2. Select provider (deterministic if session_id provided)
        let (provider_id, upstream_addr, username_template, password_template) = if let Some(sid) = client_session_id {
            // Sticky session: Deterministic provider selection
            log::debug!(
                "Sticky session '{}' for user '{}': {} → {}",
                sid,
                username,
                country_or_profile,
                resolved_country
            );
            self.select_provider_deterministic_full(sid, plan_id, &resolved_country).await?
        } else {
            // Rotating session: Random provider selection
            log::debug!(
                "Rotating session for user '{}': {} → {}",
                username,
                country_or_profile,
                resolved_country
            );
            self.select_provider_random_full(plan_id, &resolved_country).await?
        };
        
        // 3. Format session ID for provider
        let upstream_session_id = if let Some(sid) = client_session_id {
            self.format_session_for_provider(sid, &provider_id)
        } else {
            // Rotating: Generate random session compatible with provider
            self.generate_random_for_provider(&provider_id)
        };
        
        log::info!(
            "Session routing for user '{}': plan={}, country={}->{}, provider={}, session={}",
            username,
            plan_id,
            country_or_profile,
            resolved_country,
            provider_id,
            if client_session_id.is_some() { "sticky" } else { "rotating" }
        );
        
        Ok((provider_id, upstream_addr, username_template, password_template, upstream_session_id, resolved_country))
    }

    /// Resolve country deterministically (for sticky sessions) or randomly (for rotating)
    async fn resolve_country_deterministic(
        &self,
        country_or_profile: &str,
        session_id: Option<&str>,
    ) -> Result<String, Box<dyn std::error::Error>> {
        // Check if it's a virtual country profile (e.g., "EU", "TICKETMASTER")
        let country_profiles = self.cache_manager.get_country_profiles().await;
        
        if let Some(profile) = country_profiles.get(country_or_profile) {
            // Virtual country: resolve to real country
            let resolved = if let Some(sid) = session_id {
                // Sticky: Deterministic selection based on hash
                let hash = self.hash_string(&format!("{}{}", sid, country_or_profile));
                profile.select_by_hash(hash)
            } else {
                // Rotating: Random selection
                profile.select_random_country()
            };
            
            resolved.ok_or_else(|| "Failed to resolve country profile".into())
        } else {
            // Direct country code (e.g., "DE", "US")
            Ok(country_or_profile.to_string())
        }
    }
    
    /// Select provider deterministically based on session_id + plan + country
    /// Returns full provider data (for proxy.rs to use directly)
    async fn select_provider_deterministic_full(
        &self,
        session_id: &str,
        plan_id: &str,
        country: &str,
    ) -> Result<(String, String, String, String), Box<dyn std::error::Error>> {
        // Hash session_id + plan_id + country for deterministic provider selection
        let hash_input = format!("{}{}{}", session_id, plan_id, country);
        let hash = self.hash_string(&hash_input);
        
        // Use consistent hashing to select provider
        self
            .cache_manager
            .select_provider_by_hash(plan_id, country, hash)
            .await
            .ok_or("No healthy providers available".into())
    }
    
    /// Select provider randomly (for rotating sessions)
    /// Returns full provider data (for proxy.rs to use directly)
    async fn select_provider_random_full(
        &self,
        plan_id: &str,
        country: &str,
    ) -> Result<(String, String, String, String), Box<dyn std::error::Error>> {
        self
            .cache_manager
            .select_provider(plan_id, country)
            .await
            .ok_or("No healthy providers available".into())
    }
    
    /// Format session ID for provider (different providers have different requirements)
    fn format_session_for_provider(&self, client_session_id: &str, provider_id: &str) -> String {
        match provider_id {
            "iproyal" | "smartproxy" | "proxy_cheap" | "brightdata" | "flashproxy" => {
                // Alphanumeric + underscore/dash allowed
                client_session_id
                    .chars()
                    .filter(|c| c.is_alphanumeric() || *c == '-' || *c == '_')
                    .take(64)
                    .collect()
            }
            "netnut" | "oxylabs" => {
                // Only numbers allowed: Hash to numeric string
                // NetNut requires 9-digit max session IDs
                let hash = self.hash_string(client_session_id);
                let session_id = hash % 1_000_000_000; // Modulo to keep it under 9 digits
                format!("{:09}", session_id) // Zero-pad to exactly 9 digits
            }
            _ => {
                // Default: Hash to Base62 (alphanumeric, no special chars)
                self.hash_to_base62(client_session_id)
            }
        }
    }
    
    /// Hash a string to u64 (deterministic)
    fn hash_string(&self, s: &str) -> u64 {
        let mut hasher = DefaultHasher::new();
        s.hash(&mut hasher);
        hasher.finish()
    }
    
    /// Generate random session ID compatible with provider requirements
    fn generate_random_for_provider(&self, provider_id: &str) -> String {
        use rand::Rng;
        
        match provider_id {
            "netnut" | "oxylabs" => {
                // Only numbers allowed (up to 9 digits for NetNut)
                let mut rng = rand::thread_rng();
                format!("{}", rng.gen_range(100000000..999999999))
            }
            _ => {
                // Default: Alphanumeric session ID
                crate::session_utils::random_session_id()
            }
        }
    }
    
    /// Convert hash to Base62 string (alphanumeric only)
    fn hash_to_base62(&self, s: &str) -> String {
        const ALPHABET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        let mut num = self.hash_string(s);
        let mut result = Vec::new();
        
        loop {
            result.push(ALPHABET[(num % 62) as usize]);
            num /= 62;
            if num == 0 {
                break;
            }
        }
        
        result.reverse();
        String::from_utf8(result).unwrap()
    }
    
    /// Cleanup method (no-op for stateless implementation, kept for API compatibility)
    pub async fn cleanup_expired(&self) -> Result<(usize, u64), Box<dyn std::error::Error>> {
        // Stateless implementation: no cleanup needed
        Ok((0, 0))
    }
}

