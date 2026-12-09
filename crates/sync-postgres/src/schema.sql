CREATE SCHEMA IF NOT EXISTS vrcx_sakura_sync;

CREATE TABLE IF NOT EXISTS vrcx_sakura_sync.workspace (
    singleton boolean PRIMARY KEY CHECK (singleton),
    workspace_id text NOT NULL,
    epoch text NOT NULL,
    current_revision bigint NOT NULL DEFAULT 0 CHECK (current_revision >= 0),
    snapshot_record_count integer NOT NULL DEFAULT 0 CHECK (snapshot_record_count >= 0),
    snapshot_bytes bigint NOT NULL DEFAULT 100 CHECK (snapshot_bytes >= 100)
);

CREATE TABLE IF NOT EXISTS vrcx_sakura_sync.records (
    entity_key text PRIMARY KEY,
    memo text,
    revision bigint NOT NULL CHECK (revision > 0)
);

CREATE TABLE IF NOT EXISTS vrcx_sakura_sync.changes (
    revision bigint PRIMARY KEY CHECK (revision > 0),
    entity_key text NOT NULL,
    memo text
);

CREATE TABLE IF NOT EXISTS vrcx_sakura_sync.receipts (
    operation_id text PRIMARY KEY,
    request_sha256 bytea NOT NULL CHECK (octet_length(request_sha256) = 32),
    outcome jsonb NOT NULL
);

CREATE TABLE IF NOT EXISTS vrcx_sakura_sync.backups (
    id text PRIMARY KEY,
    created_at timestamptz NOT NULL,
    record_count integer NOT NULL CHECK (record_count >= 0),
    sha256 text NOT NULL,
    records jsonb NOT NULL
);
