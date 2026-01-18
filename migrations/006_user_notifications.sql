-- Migration 006: User Notifications System
-- Created: 2025-12-09
-- Purpose: Track usage warnings and notify users when approaching limits

CREATE TABLE IF NOT EXISTS user_notifications (
    id SERIAL PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    username VARCHAR(255) NOT NULL,
    plan_id VARCHAR(50) NOT NULL,
    
    -- Notification details
    notification_type VARCHAR(50) NOT NULL, -- 'usage_warning_90', 'usage_warning_95', 'usage_critical_99'
    usage_percent NUMERIC(5, 2) NOT NULL,   -- e.g., 90.50
    bytes_used BIGINT NOT NULL,
    bytes_limit BIGINT NOT NULL,
    
    -- Metadata
    created_at TIMESTAMP DEFAULT NOW(),
    read_at TIMESTAMP NULL,
    dismissed_at TIMESTAMP NULL,
    
    -- Prevent duplicate notifications for same threshold
    UNIQUE(user_id, plan_id, notification_type, created_at::DATE)
);

-- Indexes for fast queries
CREATE INDEX idx_notifications_user_unread ON user_notifications(user_id, read_at) 
    WHERE read_at IS NULL;

CREATE INDEX idx_notifications_created ON user_notifications(created_at DESC);

CREATE INDEX idx_notifications_type ON user_notifications(notification_type);

-- Example data (for testing)
-- INSERT INTO user_notifications (user_id, username, plan_id, notification_type, usage_percent, bytes_used, bytes_limit)
-- VALUES (1, 'testuser', 'SCALE', 'usage_warning_90', 92.50, 9250000000, 10000000000);

COMMENT ON TABLE user_notifications IS 'Stores user notifications for usage warnings and alerts';
COMMENT ON COLUMN user_notifications.notification_type IS 'Types: usage_warning_90 (10% left), usage_warning_95 (5% left), usage_critical_99 (1% left), usage_exceeded';
COMMENT ON COLUMN user_notifications.created_at IS 'When notification was created';
COMMENT ON COLUMN user_notifications.read_at IS 'When user viewed the notification';
COMMENT ON COLUMN user_notifications.dismissed_at IS 'When user dismissed the notification';

