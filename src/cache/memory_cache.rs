use std::{collections::HashMap, sync::Arc, time::{Duration, Instant}};

use tokio::sync::RwLock;

use crate::cache::Cache;

/// Cache entry with value and expiration timestamp
struct CacheEntry {
    value: String,
    expires_at: Instant,
}

/// High-performance memory cache with timestamp-based TTL
/// 
/// v3.12: Fixed TTL race condition - no more spawned tasks per entry
/// Instead, each entry stores its expiration timestamp and is checked on read
pub struct MemoryCache {
    cache: Arc<RwLock<HashMap<String, CacheEntry>>>,
    ttl: Duration,
}

impl MemoryCache {
    pub fn new(ttl: Duration) -> Self {
        let cache: Arc<RwLock<HashMap<String, CacheEntry>>> = Arc::new(RwLock::new(HashMap::new()));
        
        // Start background cleanup task (runs every 60s to remove expired entries)
        let cleanup_cache = cache.clone();
        tokio::spawn(async move {
            let cleanup_interval = Duration::from_secs(60);
            loop {
                tokio::time::sleep(cleanup_interval).await;
                
                let now = Instant::now();
                let mut cache_lock = cleanup_cache.write().await;
                let before_count = cache_lock.len();
                
                cache_lock.retain(|_key, entry| entry.expires_at > now);
                
                let evicted = before_count - cache_lock.len();
                if evicted > 0 {
                    log::debug!("Cache cleanup: {} entries evicted, {} remaining", evicted, cache_lock.len());
                }
            }
        });
        
        MemoryCache { cache, ttl }
    }
}

impl Cache for MemoryCache {
    async fn get_string(&self, key: &str) -> Option<String> {
        let cache = self.cache.read().await;
        let now = Instant::now();
        let cache_size = cache.len();
        
        match cache.get(key) {
            Some(entry) if entry.expires_at > now => {
                // HIT - entry exists and not expired
                Some(entry.value.clone())
            }
            Some(entry) => {
                // MISS - entry expired
                let expired_ago = now.duration_since(entry.expires_at);
                log::debug!(
                    "Cache EXPIRED: key={} expired_ago={:?} cache_size={}",
                    if key.len() > 30 { &key[..30] } else { key },
                    expired_ago,
                    cache_size
                );
                None
            }
            None => {
                // MISS - entry not found
                log::debug!(
                    "Cache NOT_FOUND: key={} cache_size={}",
                    if key.len() > 30 { &key[..30] } else { key },
                    cache_size
                );
                None
            }
        }
    }

    async fn set_string(&self, key: String, value: String) {
        let now = Instant::now();
        let expires_at = now + self.ttl;
        let mut cache = self.cache.write().await;
        let cache_size = cache.len();
        
        // Log effective TTL on every set
        log::debug!(
            "Cache SET: key={} ttl_secs={} cache_size={}",
            if key.len() > 30 { &key[..30] } else { &key },
            self.ttl.as_secs(),
            cache_size
        );
        
        cache.insert(key, CacheEntry { value, expires_at });
        
        // Update cache size metric
        crate::metrics::CACHE_SIZE.set(cache.len() as f64);
    }

    async fn get_i64(&self, key: &str) -> Option<i64> {
        let cache = self.cache.read().await;
        let now = Instant::now();
        let cache_size = cache.len();
        
        match cache.get(key) {
            Some(entry) if entry.expires_at > now => {
                entry.value.parse().ok()
            }
            Some(entry) => {
                let expired_ago = now.duration_since(entry.expires_at);
                log::debug!(
                    "Cache EXPIRED (i64): key={} expired_ago={:?} cache_size={}",
                    if key.len() > 30 { &key[..30] } else { key },
                    expired_ago,
                    cache_size
                );
                None
            }
            None => {
                log::debug!(
                    "Cache NOT_FOUND (i64): key={} cache_size={}",
                    if key.len() > 30 { &key[..30] } else { key },
                    cache_size
                );
                None
            }
        }
    }

    async fn set_i64(&self, key: String, value: i64) {
        let now = Instant::now();
        let expires_at = now + self.ttl;
        let mut cache = self.cache.write().await;
        
        log::debug!(
            "Cache SET (i64): key={} ttl_secs={} cache_size={}",
            if key.len() > 30 { &key[..30] } else { &key },
            self.ttl.as_secs(),
            cache.len()
        );
        
        cache.insert(key, CacheEntry { value: value.to_string(), expires_at });
        
        // Update cache size metric
        crate::metrics::CACHE_SIZE.set(cache.len() as f64);
    }

    async fn increment_i64(&self, key: &str, value: i64) {
        let mut cache = self.cache.write().await;
        let now = Instant::now();
        let expires_at = now + self.ttl;
        
        let current_value = cache
            .get(key)
            .filter(|entry| entry.expires_at > now)
            .and_then(|entry| entry.value.parse::<i64>().ok())
            .unwrap_or(0);
        
        cache.insert(key.to_string(), CacheEntry { 
            value: (current_value + value).to_string(), 
            expires_at 
        });
    }
}
