-- Domain tracking for analytics
-- Tracks which domains users access through the proxy

CREATE TABLE domain_usage (
    id BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    domain VARCHAR(255) NOT NULL,
    bytes_used BIGINT NOT NULL DEFAULT 0,
    request_count BIGINT NOT NULL DEFAULT 0,
    last_used_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE(user_id, domain)
);

-- Index for fast lookups by user
CREATE INDEX idx_domain_usage_user_id ON domain_usage(user_id);

-- Index for top domains queries
CREATE INDEX idx_domain_usage_bytes ON domain_usage(user_id, bytes_used DESC);

COMMENT ON TABLE domain_usage IS 'Tracks bandwidth usage per domain for each user';
COMMENT ON COLUMN domain_usage.domain IS 'Domain name (e.g., google.com, amazon.de)';
COMMENT ON COLUMN domain_usage.bytes_used IS 'Total bytes transferred for this domain';
COMMENT ON COLUMN domain_usage.request_count IS 'Number of requests to this domain';

