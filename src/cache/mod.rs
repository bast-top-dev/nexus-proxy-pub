mod memory_cache;

pub use memory_cache::MemoryCache;

pub trait Cache {
    async fn get_string(&self, key: &str) -> Option<String>;
    async fn set_string(&self, key: String, value: String);
    async fn get_i64(&self, key: &str) -> Option<i64>;
    async fn set_i64(&self, key: String, value: i64);
    async fn increment_i64(&self, key: &str, value: i64);
}
