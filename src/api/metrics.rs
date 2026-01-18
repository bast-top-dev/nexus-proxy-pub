use rocket::{get, http::ContentType};

/// GET /metrics - Prometheus metrics endpoint
#[get("/metrics")]
pub fn metrics_endpoint() -> (ContentType, String) {
    (
        ContentType::new("text", "plain"),
        crate::metrics::export_metrics(),
    )
}

