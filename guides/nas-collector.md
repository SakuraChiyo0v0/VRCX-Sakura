# NAS friend history collector

The collector runs without the desktop or a web server. It reads VRChat friend events, saves history in a dedicated SQLite directory, and uploads approved changes to your existing Sakura PostgreSQL workspace. Desktops read their synced local copies and keep their own live alerts, game logs, screenshots, notes and friend request actions.

## Before starting

1. Upgrade all desktops using the same workspace. Back up your data and initialize PostgreSQL from the desktop. Resolve pending uploads and conflicts. Import any remaining offline recorder history, then disable the recorder. Older clients can still write duplicate history.
2. Choose one VRChat account per data directory. A new device or network can trigger extra verification or invalidate sessions. Never copy a running collector's identity to another instance.
3. Use a non-root user with Docker Compose and a local, persistent filesystem that supports SQLite locking. Keep the following directory outside the checkout and shared folders. Run commands from the repository root. Replace the path and account ID and keep these settings across shell sessions.

```sh
export VRCX_COLLECTOR_HOME="$HOME/sakura-collector"
export VRCX_COLLECTOR_OWNER=usr_REPLACE-ME
export VRCX_COLLECTOR_UID="$(id -u)"
export VRCX_COLLECTOR_GID="$(id -g)"
umask 077
mkdir -p "$VRCX_COLLECTOR_HOME/data" "$VRCX_COLLECTOR_HOME/secrets"
chmod 700 "$VRCX_COLLECTOR_HOME" "$VRCX_COLLECTOR_HOME/data" "$VRCX_COLLECTOR_HOME/secrets"
key="$VRCX_COLLECTOR_HOME/secrets/key"
if [ ! -e "$key" ]; then
    (set -C && openssl rand -hex 32 > "$key")
fi
vi "$VRCX_COLLECTOR_HOME/secrets/postgres-url"
chmod 600 "$key" "$VRCX_COLLECTOR_HOME/secrets/postgres-url"
```

Enter your PostgreSQL URL on one line in the editor. Use a hostname reachable from the container, percent-encode special characters and use a trusted server certificate. Remote connections default to full TLS verification. For a private CA, mount its root certificate read-only and use its container path as the `sslrootcert` URL parameter. Use a dedicated, non-superuser database role. An administrator can pre-create `vrcx_sakura_dataset.collection_control` using the [heartbeat implementation](../crates/sync-postgres/src/dataset/collection.rs) and verify the [event schema](../crates/sync-postgres/src/dataset/events.sql). With both tables in place the collector needs no table creation, deletion or backup access.

Grant the role access to the database, usage on `vrcx_sakura_dataset` and read access to the six tables below. Limit writes as follows.

- Update only `current_revision` on `workspace`. Allow inserts on `changes` and `receipts`.
- Allow inserts on `records` and `event_observations`. Limit updates to `revision` and `source_row`, respectively.
- Allow heartbeat inserts and heartbeat and handoff updates on `collection_control`. See `heartbeat` and `finish_release` for the columns. These permissions cover the workspace. The application enforces account isolation.

Back up the key separately. Losing it prevents access to the encrypted session. Protect history with filesystem permissions and backups. The [Compose service](../crates/headless/compose.yaml) mounts only the data directory and the two secret files, with no published ports. The container user must be able to read both secrets and write to the data directory. Keep passwords, keys and session data out of shell arguments and build contexts.

## Sign in and enable collection

```sh
docker compose -f crates/headless/compose.yaml config --quiet
docker compose -f crates/headless/compose.yaml build collector
docker compose -f crates/headless/compose.yaml run --rm collector --login
docker compose -f crates/headless/compose.yaml up -d collector
docker compose -f crates/headless/compose.yaml exec collector sakura-collector --collector --health
```

Use the terminal prompts to sign in and complete extra verification. The service reuses the encrypted session. Once healthy, the collector waits for the desktop to authorize it. Open **Settings → Integrations → PostgreSQL data sync → Friend activity recording** and confirm the account, workspace and device. Enable NAS mode. Check that `status.active` becomes true before shutting down all desktops. Use two controlled changes to confirm that `lastUploadAt` advances and `pending` returns to zero. Each desktop should show the same history after syncing, without replaying old alerts.

## Optional profile history

Profile checks and additional profile history uploads default to off. Set `VRCX_COLLECTOR_REFRESH_PROFILES=true` to periodically check friend bios, links and extra fields. The first observation establishes a baseline. Intermediate changes between checks can be missed. Set `VRCX_COLLECTOR_UPLOAD_PROFILE_HISTORY=true` to allow additional field history to reach the database. Restart with the same Compose environment after changes. Turning uploads off leaves existing database copies intact.

If there is a backlog, review `status.profilePending`. Stop the service and confirm the count at the interactive prompt before uploading the retained history. Without confirmation, other history continues syncing.

```sh
docker compose -f crates/headless/compose.yaml stop collector
export VRCX_COLLECTOR_UPLOAD_PROFILE_HISTORY=true
docker compose -f crates/headless/compose.yaml run --rm collector --confirm-profile-history
docker compose -f crates/headless/compose.yaml up -d collector
```

## Recovery

- **Session expired.** Stop the service, repeat the interactive login command and start the service again. Keep the same directory and key through upgrades and container rebuilds.
- **Database disconnected.** Once activated, the collector can queue observations locally while VRChat remains connected. Check certificates, workspace identity and permissions. Keep the directory intact. The same pending operations retry after recovery.
- **Identity or assignment conflict.** If `syncError` is `identity_mismatch` or `assignment_conflict`, check the original account, workspace, database revision and device. Recording pauses and the queue is preserved. Restore the original assignment and investigate before changing any files.
- **Collector interrupted.** Check the last health update, `realtimeConnected`, `localWritable`, `gapStart` and `gapEnd`. Downtime, a lost VRChat connection or a full disk may leave permanent gaps. A quiet session can have a recent `lastSyncAt` and an older `lastUploadAt`.
- **Return to standalone.** Restore connectivity first. Request the change from the desktop and leave the service running until queued uploads finish and the desktop syncs through the last NAS revision. Then stop the service. There is no automatic or forced takeover.
