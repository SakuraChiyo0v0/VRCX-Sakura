CREATE SCHEMA IF NOT EXISTS vrcx_sakura_dataset;

CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.workspace (
    singleton boolean PRIMARY KEY CHECK (singleton),
    workspace_id text NOT NULL,
    current_revision bigint NOT NULL DEFAULT 0 CHECK (current_revision >= 0)
);

CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.changes (
    revision bigint PRIMARY KEY CHECK (revision > 0),
    key_sha256 bytea NOT NULL CHECK (octet_length(key_sha256) = 32),
    table_name text NOT NULL,
    row_identity text NOT NULL,
    row_json text
);

CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.records (
    key_sha256 bytea PRIMARY KEY CHECK (octet_length(key_sha256) = 32),
    revision bigint NOT NULL REFERENCES vrcx_sakura_dataset.changes(revision)
);

CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.receipts (
    operation_id text PRIMARY KEY,
    request_sha256 bytea NOT NULL CHECK (octet_length(request_sha256) = 32),
    applied boolean NOT NULL,
    result_revision bigint REFERENCES vrcx_sakura_dataset.changes(revision),
    CHECK (NOT applied OR result_revision IS NOT NULL)
);

CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.backups (
    id text PRIMARY KEY,
    created_at timestamptz NOT NULL,
    total_bytes bigint NOT NULL CHECK (total_bytes > 0),
    chunk_count bigint NOT NULL CHECK (chunk_count > 0),
    sha256 bytea NOT NULL CHECK (octet_length(sha256) = 32)
);

CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.backup_chunks (
    backup_id text NOT NULL REFERENCES vrcx_sakura_dataset.backups(id)
        DEFERRABLE INITIALLY DEFERRED,
    chunk_index bigint NOT NULL CHECK (chunk_index >= 0),
    data bytea NOT NULL CHECK (octet_length(data) BETWEEN 1 AND 1048576),
    PRIMARY KEY (backup_id, chunk_index)
);
