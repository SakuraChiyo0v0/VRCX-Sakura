-- Created only by the optional cache publisher, not during normal dataset setup.
CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.cache_stores (
    workspace text NOT NULL,
    owner_id text NOT NULL,
    store_id text NOT NULL,
    label text NOT NULL,
    observed_at timestamptz NOT NULL DEFAULT clock_timestamp(),
    inventory text NOT NULL,
    PRIMARY KEY (workspace,owner_id,store_id)
);
CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.cache_worlds (
    workspace text NOT NULL,
    owner_id text NOT NULL,
    store_id text NOT NULL,
    directory text NOT NULL,
    world_id text NOT NULL,
    checked_at bigint NOT NULL,
    mapping text NOT NULL,
    PRIMARY KEY (workspace,owner_id,store_id,directory),
    FOREIGN KEY (workspace,owner_id,store_id)
        REFERENCES vrcx_sakura_dataset.cache_stores (workspace,owner_id,store_id)
);
