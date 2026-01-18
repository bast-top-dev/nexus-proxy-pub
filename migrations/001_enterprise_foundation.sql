-- ============================================================================
-- Migration 001: Enterprise Foundation
-- Date: 2025-11-17
-- Description: Provider, Plan, and Country Profile Management
-- ============================================================================

-- ============================================================================
-- Provider Management
-- ============================================================================

CREATE TABLE IF NOT EXISTS providers (
    id VARCHAR(255) PRIMARY KEY,
    name VARCHAR(255) NOT NULL,
    upstream_addr VARCHAR(255) NOT NULL,
    username_template VARCHAR(512) NOT NULL,
    password_template VARCHAR(512) NOT NULL,
    is_healthy BOOLEAN DEFAULT true,
    health_check_url VARCHAR(512),
    created_at TIMESTAMPTZ DEFAULT NOW(),
    updated_at TIMESTAMPTZ DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS provider_countries (
    provider_id VARCHAR(255) REFERENCES providers(id) ON DELETE CASCADE,
    country_code VARCHAR(10) NOT NULL,
    PRIMARY KEY (provider_id, country_code)
);

CREATE TABLE IF NOT EXISTS provider_health_history (
    id BIGSERIAL PRIMARY KEY,
    provider_id VARCHAR(255) REFERENCES providers(id) ON DELETE CASCADE,
    is_healthy BOOLEAN NOT NULL,
    response_time_ms BIGINT,
    checked_at TIMESTAMPTZ DEFAULT NOW()
);

CREATE INDEX idx_provider_health_history_provider ON provider_health_history(provider_id);
CREATE INDEX idx_provider_health_history_checked ON provider_health_history(checked_at);

-- ============================================================================
-- Plan Management
-- ============================================================================

CREATE TABLE IF NOT EXISTS plans (
    id VARCHAR(255) PRIMARY KEY,
    name VARCHAR(255) NOT NULL,
    session_ttl_seconds INT DEFAULT 3600,
    description TEXT,
    created_at TIMESTAMPTZ DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS plan_providers (
    plan_id VARCHAR(255) REFERENCES plans(id) ON DELETE CASCADE,
    provider_id VARCHAR(255) REFERENCES providers(id) ON DELETE CASCADE,
    weight FLOAT DEFAULT 1.0,
    PRIMARY KEY (plan_id, provider_id)
);

-- ============================================================================
-- Custom Country Profiles (Pseudo-Länder)
-- ============================================================================

CREATE TABLE IF NOT EXISTS country_profiles (
    id VARCHAR(255) PRIMARY KEY,
    name VARCHAR(255) NOT NULL,
    description TEXT,
    created_at TIMESTAMPTZ DEFAULT NOW()
);

CREATE TABLE IF NOT EXISTS country_profile_targets (
    profile_id VARCHAR(255) REFERENCES country_profiles(id) ON DELETE CASCADE,
    target_country_code VARCHAR(2) NOT NULL,
    weight FLOAT DEFAULT 1.0,
    PRIMARY KEY (profile_id, target_country_code)
);

-- ============================================================================
-- Seed Data: Example configuration (customize for your setup)
-- ============================================================================

-- Example provider configuration
-- Replace with your upstream proxy provider details
-- Common providers: IPRoyal, Bright Data, NetNut, SmartProxy, Oxylabs
--
-- INSERT INTO providers (id, name, upstream_addr, username_template, password_template, is_healthy)
-- VALUES (
--     'your_provider',
--     'Your Provider Name',
--     'proxy.yourprovider.com:12321',
--     'your_username',
--     'your_password_template_with_{COUNTRY}_{SESSION}_placeholders',
--     true
-- );
--
-- INSERT INTO provider_countries (provider_id, country_code)
-- VALUES 
--     ('your_provider', 'US'),
--     ('your_provider', 'GB'),
--     ('your_provider', 'DE');
--
-- INSERT INTO plans (id, name, session_ttl_seconds, description)
-- VALUES ('SCALE', 'Scale Plan', 3600, 'Standard plan');
--
-- INSERT INTO plan_providers (plan_id, provider_id, weight)
-- VALUES ('SCALE', 'your_provider', 1.0);

-- ============================================================================
-- End of Migration 001
-- ============================================================================

