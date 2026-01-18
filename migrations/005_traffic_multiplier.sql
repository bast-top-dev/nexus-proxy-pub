-- Migration: Traffic Multiplier System (TMS)
-- Adds per-user traffic multiplier override

-- Add traffic_multiplier column to users table
-- NULL = use global default (1.0)
-- Value = user-specific multiplier (e.g., 1.02, 1.05, 1.0 for VIP)
ALTER TABLE users ADD COLUMN traffic_multiplier DECIMAL(4,2) DEFAULT NULL;

-- Add comment for documentation
COMMENT ON COLUMN users.traffic_multiplier IS 
'Traffic multiplier for this user. NULL = use global default (1.0), otherwise applies this multiplier to tracked bandwidth. Example: 1.02 = 2% markup, 1.00 = no markup (VIP)';

-- Index for fast lookups (optional, but good practice)
CREATE INDEX idx_users_traffic_multiplier ON users(traffic_multiplier) WHERE traffic_multiplier IS NOT NULL;

