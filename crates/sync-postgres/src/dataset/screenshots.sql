-- Optional, installed on explicit registration only. No dataset revisions.
CREATE TABLE vrcx_sakura_dataset.screenshot_libraries (
    workspace text NOT NULL,
    owner_id text NOT NULL,
    library_id text NOT NULL UNIQUE,
    PRIMARY KEY (workspace, owner_id, library_id)
);

CREATE TABLE vrcx_sakura_dataset.screenshot_objects (
    workspace text NOT NULL,
    owner_id text NOT NULL,
    library_id text NOT NULL,
    sha256 text NOT NULL CHECK (sha256 ~ '^[0-9a-f]{64}$'),
    size_bytes bigint NOT NULL CHECK (size_bytes > 0),
    format text NOT NULL CHECK (format IN ('png','jpg','webp')),
    width integer NOT NULL CHECK (width > 0),
    height integer NOT NULL CHECK (height > 0),
    captured_ms bigint NOT NULL,
    time_source text NOT NULL CHECK (time_source IN ('metadata','filename','modified')),
    world_id text,
    world_name text,
    author_id text,
    avatar_id text,
    instance_id text,
    thumbnail_sha256 text NOT NULL CHECK (thumbnail_sha256 ~ '^[0-9a-f]{64}$'),
    thumbnail_version integer NOT NULL DEFAULT 1,
    PRIMARY KEY (workspace,owner_id,library_id,sha256),
    FOREIGN KEY (workspace,owner_id,library_id)
        REFERENCES vrcx_sakura_dataset.screenshot_libraries
);
CREATE INDEX screenshot_time ON vrcx_sakura_dataset.screenshot_objects
    (workspace,owner_id,library_id,captured_ms DESC,sha256 DESC);
CREATE INDEX screenshot_world ON vrcx_sakura_dataset.screenshot_objects
    (workspace,owner_id,library_id,world_id,captured_ms DESC,sha256 DESC);
CREATE INDEX screenshot_avatar ON vrcx_sakura_dataset.screenshot_objects
    (workspace,owner_id,library_id,avatar_id,captured_ms DESC,sha256 DESC);

CREATE TABLE vrcx_sakura_dataset.screenshot_players (
    workspace text NOT NULL,
    owner_id text NOT NULL,
    library_id text NOT NULL,
    sha256 text NOT NULL,
    player_id text NOT NULL,
    inferred boolean NOT NULL,
    PRIMARY KEY (workspace,owner_id,library_id,sha256,player_id),
    FOREIGN KEY (workspace,owner_id,library_id,sha256)
        REFERENCES vrcx_sakura_dataset.screenshot_objects
);
CREATE INDEX screenshot_player ON vrcx_sakura_dataset.screenshot_players
    (workspace,owner_id,library_id,player_id,sha256);
