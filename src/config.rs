use rand::Rng;
use serde::Deserialize;
use thiserror::Error;

#[derive(Deserialize)]
pub struct ProxyConfig {
    pub id: String,
    pub name: String,
    pub port: u16,
    pub upstream_proxies: Vec<UpstreamProxy>,
}

#[derive(Deserialize)]
pub struct UpstreamProxy {
    pub countries: Vec<String>,
    pub upstream_addr: String,
    pub username: String,
    pub password: String,
    pub probability: f64,
}

#[derive(Error, Debug)]
pub enum ProxyConfigError {
    #[error("Failed to validate probability: {0}")]
    ProbabilityError(String),
    #[error("Serde error: {0}")]
    SerdeError(#[from] serde_json::Error),
    #[error("IO error: {0}")]
    IoError(#[from] std::io::Error),
}

pub fn parse_proxy_config_from_str(config: &str) -> Result<ProxyConfig, ProxyConfigError> {
    let config: ProxyConfig = serde_json::from_str(config)?;

    config.upstream_proxies.iter().try_for_each(|upstream| {
        if upstream.probability < 0.0 || upstream.probability > 1.0 {
            Err(ProxyConfigError::ProbabilityError(format!(
                "Invalid probability value: {} for upstream proxy: {}",
                upstream.probability, upstream.upstream_addr
            )))
        } else {
            Ok(())
        }
    })?;

    Ok(config)
}

pub fn parse_proxy_config_from_file(path: &str) -> Result<ProxyConfig, ProxyConfigError> {
    let config_str = std::fs::read_to_string(path)?;
    parse_proxy_config_from_str(&config_str)
}

impl ProxyConfig {
    fn get_upstream_proxy_candidates(&self, country_code: &str) -> Vec<&UpstreamProxy> {
        self.upstream_proxies
            .iter()
            .filter(|upstream| upstream.countries.contains(&country_code.to_string()))
            .collect()
    }

    ///
    /// Returns an upstream proxy based on the session's country code.
    ///
    /// If no suitable proxy is found, returns None.
    /// If multiple proxies are available, one is randomly selected based on their configured probabilities.
    ///
    pub fn get_upstream_proxy(&self, country_code: &str) -> Option<&UpstreamProxy> {
        let candidates = self.get_upstream_proxy_candidates(country_code);
        if candidates.is_empty() {
            None
        } else {
            // Randomly select an upstream proxy based on the configured probabilities
            let mut rng = rand::rng();
            let total_probability: f64 =
                candidates.iter().map(|upstream| upstream.probability).sum();
            let mut random_value = rng.random_range(0.0..total_probability);

            for upstream in candidates {
                if random_value < upstream.probability {
                    return Some(upstream);
                }
                random_value -= upstream.probability;
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_proxy_config_valid() {
        let config_str = r#"
        {
            "id": "SMART_RESIDENTIAL",
            "name": "Smart Residential",
            "port": 5000,
            "upstream_proxies": [
                {
                    "countries": ["US", "CA", "GB"],
                    "upstream_addr": "proxy1.example.com:1234",
                    "username": "user1",
                    "password": "pass1",
                    "probability": 0.5
                },
                {
                    "countries": ["US", "CA", "GB"],
                    "upstream_addr": "proxy2.example.com:1234",
                    "username": "user2",
                    "password": "pass2",
                    "probability": 0.5
                }
            ]
        }
        "#;

        let config = parse_proxy_config_from_str(config_str).unwrap();
        assert_eq!(config.id, "SMART_RESIDENTIAL");
        assert_eq!(config.name, "Smart Residential");
        assert_eq!(config.port, 5000);
        assert_eq!(config.upstream_proxies.len(), 2);

        assert_eq!(config.upstream_proxies[0].countries, vec!["US", "CA", "GB"]);
        assert_eq!(
            config.upstream_proxies[0].upstream_addr,
            "proxy1.example.com:1234"
        );
        assert_eq!(config.upstream_proxies[0].username, "user1");
        assert_eq!(config.upstream_proxies[0].password, "pass1");
        assert_eq!(config.upstream_proxies[0].probability, 0.5);
        assert_eq!(config.upstream_proxies[1].countries, vec!["US", "CA", "GB"]);
        assert_eq!(
            config.upstream_proxies[1].upstream_addr,
            "proxy2.example.com:1234"
        );
        assert_eq!(config.upstream_proxies[1].username, "user2");
        assert_eq!(config.upstream_proxies[1].password, "pass2");
        assert_eq!(config.upstream_proxies[1].probability, 0.5);
    }

    #[test]
    fn test_parse_proxy_config_invalid_prob() {
        let config_str = r#"
        {
            "id": "SMART_RESIDENTIAL",
            "name": "Smart Residential",
            "port": 5000,
            "upstream_proxies": [
                {
                    "countries": ["US", "CA", "GB"],
                    "upstream_addr": "proxy1.example.com:1234",
                    "username": "user1",
                    "password": "pass1",
                    "probability": -0.5
                },
                {
                    "countries": ["US", "CA", "GB"],
                    "upstream_addr": "proxy2.example.com:1234",
                    "username": "user2",
                    "password": "pass2",
                    "probability": 0.5
                }
            ]
        }
        "#;

        let error = parse_proxy_config_from_str(config_str).err().unwrap();
        assert_eq!(
            error.to_string(),
            "Failed to validate probability: Invalid probability value: -0.5 for upstream proxy: proxy1.example.com:1234"
        );
    }
}
