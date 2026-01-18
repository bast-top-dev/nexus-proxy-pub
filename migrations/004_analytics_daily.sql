-- Analytics: Daily Domain Usage Tracking
-- Enables accurate daily usage breakdown per user, plan, and domain
-- Retention: 7 days for detailed data, 14 days for aggregated stats

-- ============================================================================
-- STEP 1: Create new table with daily granularity
-- ============================================================================

CREATE TABLE domain_usage_daily (
    id BIGSERIAL PRIMARY KEY,
    user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    plan_id VARCHAR(50) NOT NULL,
    domain VARCHAR(255) NOT NULL,
    usage_date DATE NOT NULL,
    bytes_used BIGINT NOT NULL DEFAULT 0,
    request_count BIGINT NOT NULL DEFAULT 0,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    
    -- Ensure one entry per user/plan/domain/day
    UNIQUE(user_id, plan_id, domain, usage_date)
);

-- ============================================================================
-- STEP 2: Indexes for fast queries
-- ============================================================================

-- Fast user + date lookups (for Dashboard queries)
CREATE INDEX idx_domain_daily_user_date 
    ON domain_usage_daily(user_id, usage_date DESC);

-- Fast user + plan + date lookups (for per-plan analytics)
CREATE INDEX idx_domain_daily_user_plan_date 
    ON domain_usage_daily(user_id, plan_id, usage_date DESC);

-- Fast domain lookups (for "top domains" queries)
CREATE INDEX idx_domain_daily_bytes 
    ON domain_usage_daily(user_id, bytes_used DESC);

-- Partial index: Only recent data (performance optimization)
CREATE INDEX idx_domain_daily_recent 
    ON domain_usage_daily(user_id, plan_id, usage_date DESC)
    WHERE usage_date >= CURRENT_DATE - INTERVAL '14 days';

-- ============================================================================
-- STEP 3: Migrate data from old table (if exists)
-- ============================================================================

DO $$
BEGIN
    IF EXISTS (SELECT FROM information_schema.tables WHERE table_name = 'domain_usage') THEN
        -- Migrate old data (assume SOLVE plan for old entries)
        INSERT INTO domain_usage_daily (user_id, plan_id, domain, usage_date, bytes_used, request_count, created_at)
        SELECT 
            user_id,
            'SOLVE' as plan_id, -- Default plan for legacy data
            domain,
            DATE(last_used_at) as usage_date,
            bytes_used,
            request_count,
            created_at
        FROM domain_usage
        ON CONFLICT (user_id, plan_id, domain, usage_date) DO NOTHING;
        
        -- Rename old table (keep as backup)
        ALTER TABLE domain_usage RENAME TO domain_usage_legacy;
        
        RAISE NOTICE 'Migrated data from domain_usage to domain_usage_daily';
    END IF;
END $$;

-- ============================================================================
-- STEP 4: Automatic cleanup function (optional, can be run via cron)
-- ============================================================================

-- Function to clean up old data (keeps last 7 days)
CREATE OR REPLACE FUNCTION cleanup_old_analytics()
RETURNS INTEGER AS $$
DECLARE
    deleted_count INTEGER;
BEGIN
    DELETE FROM domain_usage_daily
    WHERE usage_date < CURRENT_DATE - INTERVAL '7 days';
    
    GET DIAGNOSTICS deleted_count = ROW_COUNT;
    RETURN deleted_count;
END;
$$ LANGUAGE plpgsql;

-- ============================================================================
-- STEP 5: Comments for documentation
-- ============================================================================

COMMENT ON TABLE domain_usage_daily IS 'Daily domain usage tracking per user, plan, and domain (7-day retention)';
COMMENT ON COLUMN domain_usage_daily.plan_id IS 'Plan ID (SOLVE, SCALE, OPUS, MOBILE)';
COMMENT ON COLUMN domain_usage_daily.usage_date IS 'Date of usage (no time component for daily aggregation)';
COMMENT ON COLUMN domain_usage_daily.bytes_used IS 'Total bytes used for this domain on this date';
COMMENT ON COLUMN domain_usage_daily.request_count IS 'Number of requests to this domain on this date';

-- ============================================================================
-- MANUAL CLEANUP (run this daily via cron or systemd timer)
-- ============================================================================

-- Example: Delete data older than 7 days
-- DELETE FROM domain_usage_daily WHERE usage_date < CURRENT_DATE - INTERVAL '7 days';

-- Or use the function:
-- SELECT cleanup_old_analytics();

RAISE NOTICE '✅ Migration 004: Analytics daily tracking created successfully';
RAISE NOTICE '📊 Retention: 7 days for detailed data, 14 days for aggregated stats';
RAISE NOTICE '🧹 Run "SELECT cleanup_old_analytics();" daily to remove old data';

