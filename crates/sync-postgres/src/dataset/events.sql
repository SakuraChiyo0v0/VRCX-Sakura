ALTER TABLE vrcx_sakura_dataset.receipts
    ADD COLUMN IF NOT EXISTS coalesced boolean NOT NULL DEFAULT false;

CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.event_observations (
    source_id text NOT NULL,
    source_key bytea NOT NULL CHECK (octet_length(source_key) = 32),
    canonical_key bytea NOT NULL REFERENCES vrcx_sakura_dataset.records(key_sha256),
    subject bytea NOT NULL CHECK (octet_length(subject) = 32),
    signature bytea NOT NULL CHECK (octet_length(signature) = 32),
    observed_at_ns bigint NOT NULL,
    source_row text NOT NULL,
    PRIMARY KEY (source_id, source_key),
    UNIQUE (canonical_key, source_id)
);

CREATE INDEX IF NOT EXISTS event_observations_subject_time_idx
    ON vrcx_sakura_dataset.event_observations (subject, observed_at_ns);
