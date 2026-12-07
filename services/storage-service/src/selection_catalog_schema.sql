CREATE TABLE IF NOT EXISTS storage_sql_selections (
    id UUID PRIMARY KEY,
    device_id UUID NOT NULL,
    owner_subject TEXT NOT NULL,
    application_id UUID NOT NULL,
    resource_id UUID NOT NULL,
    selected BOOLEAN NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS storage_sql_selections_tuple ON storage_sql_selections (device_id, owner_subject, application_id, resource_id);
CREATE INDEX IF NOT EXISTS storage_sql_selections_device ON storage_sql_selections (device_id, selected);
CREATE INDEX IF NOT EXISTS storage_sql_selections_resource ON storage_sql_selections (owner_subject, application_id, resource_id, selected);

CREATE TABLE IF NOT EXISTS storage_kv_selections (
    id UUID PRIMARY KEY,
    device_id UUID NOT NULL,
    owner_subject TEXT NOT NULL,
    application_id UUID NOT NULL,
    resource_id UUID NOT NULL,
    selected BOOLEAN NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS storage_kv_selections_tuple ON storage_kv_selections (device_id, owner_subject, application_id, resource_id);
CREATE INDEX IF NOT EXISTS storage_kv_selections_device ON storage_kv_selections (device_id, selected);
CREATE INDEX IF NOT EXISTS storage_kv_selections_resource ON storage_kv_selections (owner_subject, application_id, resource_id, selected);

CREATE TABLE IF NOT EXISTS storage_filesystem_selections (
    id UUID PRIMARY KEY,
    device_id UUID NOT NULL,
    owner_subject TEXT NOT NULL,
    application_id UUID NOT NULL,
    resource_id UUID NOT NULL,
    selected BOOLEAN NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS storage_filesystem_selections_tuple ON storage_filesystem_selections (device_id, owner_subject, application_id, resource_id);
CREATE INDEX IF NOT EXISTS storage_filesystem_selections_device ON storage_filesystem_selections (device_id, selected);
CREATE INDEX IF NOT EXISTS storage_filesystem_selections_resource ON storage_filesystem_selections (owner_subject, application_id, resource_id, selected);
