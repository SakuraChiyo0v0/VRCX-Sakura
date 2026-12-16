-- Optional. Install only for trusted desktops and an explicitly write-enabled worker.
-- One short-lived command slot per store. A new worker cannot inherit an old command.
CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.cache_cleanup (
    workspace text NOT NULL,
    owner_id text NOT NULL,
    store_id text NOT NULL,
    worker text NOT NULL,
    seen_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    ticket text,
    issued_at timestamptz,
    payload text CHECK (octet_length(payload) <= 2097152),
    reply text CHECK (octet_length(reply) <= 65536),
    PRIMARY KEY (workspace,owner_id,store_id),
    FOREIGN KEY (workspace,owner_id,store_id)
        REFERENCES vrcx_sakura_dataset.cache_stores (workspace,owner_id,store_id)
);
REVOKE ALL ON vrcx_sakura_dataset.cache_cleanup FROM PUBLIC;
