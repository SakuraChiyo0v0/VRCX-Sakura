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
- Update both the desktop and the collector to distinguish desktop sleep from a collection outage. The collector adds nullable `coverage_start bigint` and `coverage_at timestamptz` columns when it owns the table. For a restricted role, have the table owner add these columns and grant the collector read and write access. Missing columns or write permissions retain the previous recovery behavior.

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

## Power loss and recovery

Desktop buffering is available from `2.37.0-sakura.18`. Managed desktops on `2.37.0-sakura.17` or earlier do not keep this copy. No shared filesystem or collector upgrade is required.

From `2.37.0-sakura.19`, open the regular feed, a column or a profile feed to see locally saved presence, location, status, status text, avatar and bio changes. Hover over the NAS indicator for details. Pending observations remain readable until the desktop pulls confirmed history. Failed pulls retry automatically. Timestamps and details may change after matching. Relationship changes still follow the friend log sync process.

1. **Confirm the assignment.** Sync each participating desktop and check that the same account shows NAS mode. A desktop that previously confirmed this assignment can upgrade offline using its local state. Keep Sakura signed in, connected to VRChat and saving feed events.
2. **Keep local files during the outage.** Hover over the status bar or open **Settings → Integrations → PostgreSQL data sync → Friend activity recording**. The buffer includes about two minutes of overlapping events, some already on the NAS. After a connection failure, missed heartbeat or reported gap, observations awaiting review stay in local SQLite across restarts. They stay out of regular history and cloud backups. Check free disk space during a long outage.
3. **Restore the original services.** Bring back the same PostgreSQL workspace and collector and resume sync if you paused it. Desktop sync normally runs every 30 seconds. Repeated failures increase the delay to five minutes at most. Desktops wait for the collector to recover, confirm a fresh heartbeat or closed gap and clear its backlog. They then reconcile batches against shared history. A lost receipt retries with the same operation ID. Normal sync distributes recovered history without replaying alerts.
4. **Check the counts.** The pending count can return to zero while new observations remain in the rolling buffer. Recovered counts only include additions from this desktop during this assignment. A second PC may add nothing if the first already filled the gap. The last reported collector gap is shown in local time and may predate the current outage.

Coverage includes observed presence, visible location, status and status text, avatars, bio changes with a known baseline, friendship changes, display names and trust levels. Recovery does not enable extra profile polling or additional profile uploads. Turning off feed persistence limits buffering to relationship history. Events that no device saw or saved may be lost permanently.

Each PC keeps its own queue. Matching considers account, subject, transition and observation time, preserving identifiable round trips. The usual window is eight seconds, or two seconds for adding and removing friends. Differences in clocks, visibility or ambiguous matches can leave duplicates. Changing the workspace, restoring a profile, replacing a collector or starting a new assignment isolates incompatible queues. Let the original workspace finish reconciling before switching and preserve the original files and key.

## Recovery

- **Session expired.** Stop the service, repeat the interactive login command and start the service again. Keep the same directory and key through upgrades and container rebuilds.
- **Database disconnected.** Once activated, the collector can queue observations locally while VRChat remains connected. Check certificates, workspace identity and permissions. Keep the directory intact. The same pending operations retry after recovery.
- **Identity or assignment conflict.** If `syncError` is `identity_mismatch` or `assignment_conflict`, check the original account, workspace, database revision and device. Recording pauses and the queue is preserved. Restore the original assignment and investigate before changing any files.
- **Collector interrupted.** Check the last health update, `realtimeConnected`, `localWritable`, `gapStart` and `gapEnd`. Downtime, a lost VRChat connection or a full disk may leave permanent gaps. A quiet session can have a recent `lastSyncAt` and an older `lastUploadAt`.
- **Return to standalone.** Restore connectivity first. Request the change from the desktop and leave the service running until queued uploads finish and the desktop syncs through the last NAS revision. Then stop the service. Buffering keeps the NAS assignment in place. Forced takeover is unavailable.

## Friend numbers

On the desktop, select **Friend List → More → Restore friend numbers → Local snapshot**. Check the roster before saving. Each account can save one reference in `friend-numbers-*.json` in the local data directory. Keep the file private. It contains friend IDs, numbers and timestamps for identifying re-additions. Sync and restore leave it intact.

Search the preview by name or number. Confirmation applies the full preview, preserving gaps and placing new and re-added friends at the end. The NAS adopts synced desktop numbers only when both rosters have exactly the same IDs and all numbers are positive and unique. Historical events retain their original numbers.
