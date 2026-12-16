CREATE TABLE IF NOT EXISTS databases (
    id UUID PRIMARY KEY,
    owner_subject TEXT NOT NULL,
    application_id UUID NOT NULL,
    resource_id UUID NOT NULL,
    name TEXT,
    initializing BOOLEAN NOT NULL DEFAULT FALSE,
    deleted BOOLEAN NOT NULL DEFAULT FALSE
);
CREATE INDEX IF NOT EXISTS databases_scope ON databases (owner_subject, application_id, resource_id);

CREATE TABLE IF NOT EXISTS kv_databases (
    id UUID PRIMARY KEY,
    owner_subject TEXT NOT NULL,
    application_id UUID NOT NULL,
    resource_id UUID NOT NULL,
    name TEXT,
    initializing BOOLEAN NOT NULL DEFAULT FALSE,
    deleted BOOLEAN NOT NULL DEFAULT FALSE
);
CREATE INDEX IF NOT EXISTS kv_databases_scope ON kv_databases (owner_subject, application_id, resource_id);

CREATE INDEX IF NOT EXISTS databases_identity ON databases (resource_id);
CREATE INDEX IF NOT EXISTS kv_databases_identity ON kv_databases (resource_id);

CREATE TABLE IF NOT EXISTS resource_grants (
    id TEXT PRIMARY KEY,
    application_id UUID NOT NULL,
    kind TEXT NOT NULL,
    resource_id UUID NOT NULL,
    member_subject TEXT NOT NULL,
    can_write BOOLEAN NOT NULL,
    public_key BLOB NOT NULL,
    wrapped_key BLOB NOT NULL,
    state TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS resource_grants_member ON resource_grants (application_id, kind, resource_id, member_subject);
