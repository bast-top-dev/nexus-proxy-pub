-- User Management Features
-- Add is_blocked column to users table

ALTER TABLE users
ADD COLUMN is_blocked BOOLEAN DEFAULT false;

CREATE INDEX idx_users_blocked ON users(is_blocked) WHERE is_blocked = true;

COMMENT ON COLUMN users.is_blocked IS 'Whether the user is blocked from using the proxy';

