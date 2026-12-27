-- A reference to the user's existing file, never a copy of the original.
CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.nas_photo_metadata (
    workspace text NOT NULL,
    source_id text NOT NULL CHECK (source_id ~ '^[a-f0-9]{64}$'),
    relative_path text NOT NULL CHECK (relative_path <> '' AND relative_path !~ '(^/|(^|/)\.\.?(/|$)|:)' AND strpos(relative_path,chr(92))=0),
    bytes bigint NOT NULL CHECK (bytes > 0),
    modified_ms bigint NOT NULL,
    captured_ms bigint NOT NULL,
    width integer,
    height integer,
    world_id text,
    world_name text,
    author_id text,
    avatar_id text,
    player_ids text[] NOT NULL,
    inferred boolean NOT NULL,
    metadata_status text NOT NULL CHECK (metadata_status IN ('parsed','absent','error')),
    fingerprint text NOT NULL,
    updated_at timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY(workspace,source_id,relative_path)
);
CREATE INDEX IF NOT EXISTS nas_photo_world ON vrcx_sakura_dataset.nas_photo_metadata(workspace,source_id,world_id,captured_ms DESC);
CREATE INDEX IF NOT EXISTS nas_photo_avatar ON vrcx_sakura_dataset.nas_photo_metadata(workspace,source_id,avatar_id,captured_ms DESC);
CREATE INDEX IF NOT EXISTS nas_photo_time ON vrcx_sakura_dataset.nas_photo_metadata(workspace,source_id,captured_ms DESC);
CREATE INDEX IF NOT EXISTS nas_photo_players ON vrcx_sakura_dataset.nas_photo_metadata USING gin(player_ids);
