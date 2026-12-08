CREATE TABLE IF NOT EXISTS devices (
    id UUID PRIMARY KEY,
    name TEXT,
    public_key TEXT,
    address TEXT,
    admin_allowed BOOLEAN NOT NULL DEFAULT true,
    state INTEGER,
    approved_at INTEGER,
    revoked_at INTEGER,
    created_at INTEGER,
    updated_at INTEGER
);
CREATE UNIQUE INDEX IF NOT EXISTS devices_public_key ON devices (public_key);

CREATE TABLE IF NOT EXISTS local_device_enrollments (
    device_id TEXT PRIMARY KEY,
    enrollment_code_hash BLOB,
    enrollment_expires_at INTEGER,
    pairing_accepting_public_key TEXT
);

CREATE TABLE IF NOT EXISTS local_device_pairing_requests (
    device_id TEXT PRIMARY KEY,
    requester TEXT NOT NULL,
    public_key TEXT NOT NULL,
    name TEXT NOT NULL,
    address TEXT NOT NULL,
    accepting_public_key TEXT NOT NULL
);
