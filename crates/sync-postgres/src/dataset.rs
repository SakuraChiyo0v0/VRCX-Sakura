mod backup;
pub mod cache;
pub mod collection;
mod dedup;
mod events;
pub mod nas_photos;
pub mod screenshots;

use std::collections::HashMap;

use sha2::{Digest, Sha256};
use sqlx::{postgres::PgRow, PgConnection, PgPool, Postgres, Row, Transaction};
use uuid::Uuid;
use vrcx_0_sync_protocol::dataset::{
    event::{observation, EventObservation},
    DatasetKey, DatasetMutation, DatasetPushResult, DatasetRecord, DatasetRow,
};

use crate::StoreError;
use events::Events;

pub use backup::{DatasetBackupDownload, DatasetBackupUpload, DATASET_BACKUP_CHUNK_BYTES};
pub use dedup::{DedupPair, DedupRemoteRow, DedupSnapshot, NasEvidence, DEDUP_LIMIT};

pub const DATASET_PUSH_LIMIT: usize = 128;
pub const DATASET_PULL_LIMIT: u32 = 512;
const PULL_PAGE_BYTES: i64 = 16 * 1024 * 1024;

type Hash = [u8; 32];

#[derive(Clone)]
pub struct DatasetStore {
    pool: PgPool,
}

/// Duration is filled in after leaving a room. Keep canonical identity and timestamps,
/// but take a more complete observation before acknowledging an automatic match.
fn longer_duration(current: &DatasetRow, incoming: &DatasetRow) -> Option<String> {
    let table = &current.key.table;
    if table != &incoming.key.table
        || !(table.ends_with("_feed_gps") || table.ends_with("_feed_online_offline"))
    {
        return None;
    }
    let mut row: serde_json::Value = serde_json::from_str(current.row.as_deref()?).ok()?;
    let source: serde_json::Value = serde_json::from_str(incoming.row.as_deref()?).ok()?;
    let duration = source["time"].as_i64()?;
    if duration <= row["time"].as_i64().unwrap_or(0).max(0) {
        return None;
    }
    row["time"] = duration.into();
    Some(row.to_string())
}

/// Local retention or clearing and revisiting before the next scan must not
/// silently replace a shared history. Only an explicit conflict resolution
/// supplies the resolving profile for these updates. Still require the exact
/// remote revision, including when the request is replayed.
fn resets_local_history(current: &DatasetRecord, change: &DatasetMutation) -> bool {
    let table = change.row.key.table.as_str();
    let Some(previous) = current.row.row.as_deref() else {
        return false;
    };
    if change.source_id.is_some() {
        return false;
    }
    let Some(next) = change.row.row.as_deref() else {
        // Also protect deletion requests queued by a previous app version.
        return table == "browse_history" || table.ends_with("_feed_avatar");
    };
    if table != "browse_history" {
        return false;
    }
    let visits = |raw: &str| {
        let row: serde_json::Value = serde_json::from_str(raw).ok()?;
        Some((
            row["first_viewed_at"].as_str()?.to_owned(),
            row["view_count"].as_i64()?,
        ))
    };
    match (visits(previous), visits(next)) {
        (Some((first, old_count)), Some((new_first, new_count))) => {
            first != new_first || new_count < old_count
        }
        _ => true,
    }
}

impl DatasetStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Inspect an existing workspace without creating a schema or changing any data.
    pub async fn probe(&self) -> Result<Option<String>, StoreError> {
        let mut tx = self.read_transaction().await?;
        let exists: bool = sqlx::query_scalar(
            "SELECT pg_catalog.to_regclass('vrcx_sakura_dataset.workspace') IS NOT NULL",
        )
        .fetch_one(&mut *tx)
        .await?;
        let id = if exists {
            Some(read_workspace(&mut tx, WorkspaceLock::Read).await?.0)
        } else {
            None
        };
        tx.commit().await?;
        Ok(id)
    }

    /// Create this adapter's schema without modifying the original memo workspace.
    pub async fn initialize(&self) -> Result<String, StoreError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(214373026410103::bigint)")
            .execute(&mut *tx)
            .await?;
        sqlx::raw_sql(include_str!("dataset/schema.sql"))
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO vrcx_sakura_dataset.workspace(singleton, workspace_id)
             VALUES (true, $1) ON CONFLICT DO NOTHING",
        )
        .bind(Uuid::new_v4().to_string())
        .execute(&mut *tx)
        .await?;
        let (id, _) = read_workspace(&mut tx, WorkspaceLock::Read).await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Capture an upper bound for a finite replay while other devices keep writing.
    pub async fn head(&self, workspace: &str) -> Result<i64, StoreError> {
        let mut conn = self.pool.acquire().await?;
        verify_workspace(&mut conn, workspace, WorkspaceLock::Read).await
    }

    /// Read the current revision of a key from the same snapshot as workspace validation.
    pub async fn record(
        &self,
        workspace: &str,
        key: &DatasetKey,
    ) -> Result<Option<DatasetRecord>, StoreError> {
        let hash = key_hash(key)?;
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let record = load_records(&mut tx, &[&hash]).await?.remove(&hash);
        if record.as_ref().is_some_and(|record| &record.row.key != key) {
            return Err(StoreError::DatasetIntegrity);
        }
        tx.commit().await?;
        Ok(record)
    }

    /// Read the common browse snapshot only if no deletion interrupted that history.
    pub async fn browse_baseline(
        &self,
        workspace: &str,
        key: &DatasetKey,
        after: i64,
        through: i64,
    ) -> Result<Option<DatasetRecord>, StoreError> {
        if key.table != "browse_history" || after < 1 || through <= after {
            return Ok(None);
        }
        let hash = key_hash(key)?;
        let mut tx = self.read_transaction().await?;
        let head = verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        if through > head {
            return Ok(None);
        }
        let row = sqlx::query(
            "WITH history AS (
                 SELECT revision, row_json::jsonb AS data,
                        lag((row_json::jsonb->>'view_count')::bigint) OVER (ORDER BY revision) AS prior_count
                 FROM vrcx_sakura_dataset.changes
                 WHERE revision BETWEEN $1 AND $3 AND key_sha256 = $2
             )
             SELECT base.revision, base.table_name, base.row_identity, base.row_json
             FROM vrcx_sakura_dataset.changes base
             WHERE base.revision = $1 AND base.key_sha256 = $2 AND base.row_json IS NOT NULL
               AND NOT EXISTS (
                   SELECT 1 FROM history
                   WHERE data IS NULL
                      OR (data->>'first_viewed_at') IS DISTINCT FROM (base.row_json::jsonb->>'first_viewed_at')
                      OR (data->>'view_count')::bigint < prior_count
               )",
        )
        .bind(after)
        .bind(hash.as_slice())
        .bind(through)
        .fetch_optional(&mut *tx)
        .await?;
        let record = row.as_ref().map(read_record).transpose()?;
        tx.commit().await?;
        if record.as_ref().is_some_and(|record| record.row.key != *key) {
            return Err(StoreError::DatasetIntegrity);
        }
        Ok(record)
    }

    pub async fn push(
        &self,
        workspace: &str,
        mutations: &[DatasetMutation],
    ) -> Result<Vec<DatasetPushResult>, StoreError> {
        self.push_as(workspace, mutations, collection::Writer::Desktop(&[]))
            .await
    }

    pub async fn push_as(
        &self,
        workspace: &str,
        mutations: &[DatasetMutation],
        writer: collection::Writer<'_>,
    ) -> Result<Vec<DatasetPushResult>, StoreError> {
        if mutations.len() > DATASET_PUSH_LIMIT {
            return Err(StoreError::InvalidDatasetRequest(
                "too many mutations in one batch",
            ));
        }
        let prepared = mutations
            .iter()
            .map(PreparedMutation::new)
            .collect::<Result<Vec<_>, _>>()?;
        let mut tx = self.pool.begin().await?;
        // Holding this lock until commit ensures another writer cannot publish a later revision
        // before the entire batch has been committed.
        let mut revision = verify_workspace(&mut tx, workspace, WorkspaceLock::Write).await?;
        collection::authorize(&mut tx, workspace, &writer, mutations).await?;
        let recovery = matches!(writer, collection::Writer::Recovery(..));
        let gap = match &writer {
            collection::Writer::Recovery(_, gap) => *gap,
            _ => None,
        };
        events::ensure_schema(&mut tx).await?;
        let ids: Vec<_> = prepared
            .iter()
            .map(|change| change.operation_id())
            .collect();
        let mut receipts = load_receipts(&mut tx, &ids).await?;
        let mut events = Events::load(&mut tx, &prepared, gap).await?;
        let mut keys: Vec<_> = prepared
            .iter()
            .map(|change| change.key)
            .chain(events.known_keys())
            .collect();
        keys.sort_unstable();
        keys.dedup();
        let key_refs: Vec<_> = keys.iter().map(|key| key.as_slice()).collect();
        let mut latest = load_records(&mut tx, &key_refs).await?;
        let mut changes = Vec::with_capacity(prepared.len());
        let mut new_receipts = Vec::with_capacity(prepared.len());
        let mut outcomes = Vec::with_capacity(prepared.len());
        for change in &prepared {
            let prior = match receipts.get(change.operation_id()) {
                Some(prior) => {
                    if prior.hash != change.request_hash {
                        return Err(StoreError::OperationReuse);
                    }
                    outcomes.push(prior.outcome.clone());
                    continue;
                }
                None => latest.get(&change.key),
            };
            if prior.is_some_and(|record| record.row.key != change.mutation.row.key) {
                return Err(StoreError::DatasetIntegrity);
            }
            let matched = events.known_alias(change).or_else(|| {
                if prior.is_none() {
                    events.candidate(change, &latest, &prepared, recovery)
                } else {
                    None
                }
            });
            let recovery_match = match &writer {
                collection::Writer::Recovery(scope, _) if prior.is_none() && matched.is_none() => {
                    if let Some(record) = gap.and_then(|window| {
                        events.restart_snapshot(change, &latest, window, &scope.device)
                    }) {
                        Some(record.clone())
                    } else {
                        events::recovered_roster_add(&mut tx, change, &prepared, &scope.device)
                            .await?
                    }
                }
                _ => None,
            };
            let outcome = if let Some(record) = recovery_match {
                // Receipt only. Never extend the normal matching window with a snapshot.
                DatasetPushResult::Coalesced(record)
            } else if let Some(key) = matched {
                let record = latest.get_mut(&key).ok_or(StoreError::DatasetIntegrity)?;
                if let Some(merged) =
                    longer_duration(&record.row, &change.mutation.row).filter(|_| !recovery)
                {
                    revision = revision
                        .checked_add(1)
                        .ok_or(StoreError::DatasetIntegrity)?;
                    record.revision = revision;
                    record.row.row = Some(merged);
                    changes.push((key, record.clone()));
                }
                events.remember(change, key);
                DatasetPushResult::Coalesced(record.clone())
            } else if prior.map_or(0, |record| record.revision) == change.mutation.base_revision
                && !prior.is_some_and(|record| resets_local_history(record, change.mutation))
            {
                revision = revision
                    .checked_add(1)
                    .ok_or(StoreError::DatasetIntegrity)?;
                let record = DatasetRecord {
                    revision,
                    row: change.mutation.row.clone(),
                };
                latest.insert(change.key, record.clone());
                changes.push((change.key, record.clone()));
                events.remember(change, change.key);
                DatasetPushResult::Applied(record)
            } else {
                if prior.is_some_and(|record| record.row == change.mutation.row) {
                    events.remember(change, change.key);
                }
                DatasetPushResult::Conflict(prior.cloned())
            };
            let receipt = Receipt {
                hash: change.request_hash,
                outcome,
            };
            outcomes.push(receipt.outcome.clone());
            new_receipts.push(change.operation_id());
            receipts.insert(change.operation_id().to_owned(), receipt);
        }
        if !changes.is_empty() {
            save_changes(&mut tx, &changes).await?;
            sqlx::query(
                "UPDATE vrcx_sakura_dataset.workspace SET current_revision = $1 WHERE singleton",
            )
            .bind(revision)
            .execute(&mut *tx)
            .await?;
        }
        events.save(&mut tx).await?;
        if !new_receipts.is_empty() {
            save_receipts(&mut tx, &new_receipts, &receipts).await?;
        }
        tx.commit().await?;
        let coalesced = new_receipts
            .iter()
            .filter(|id| matches!(receipts[**id].outcome, DatasetPushResult::Coalesced(_)))
            .count();
        if coalesced > 0 {
            tracing::debug!(
                coalesced,
                changes = changes.len(),
                "Applied dataset event matching"
            );
        }
        Ok(outcomes)
    }

    /// Fetch an ordered prefix. A page may end early to limit memory, so use the last
    /// revision as the next cursor and keep reading until an empty page or a fixed head.
    pub async fn pull(
        &self,
        workspace: &str,
        after: i64,
        limit: u32,
    ) -> Result<Vec<DatasetRecord>, StoreError> {
        if after < 0 || !(1..=DATASET_PULL_LIMIT).contains(&limit) {
            return Err(StoreError::InvalidDatasetRequest(
                "invalid pull cursor or page size",
            ));
        }
        let mut tx = self.read_transaction().await?;
        let head = verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        if after > head {
            return Err(StoreError::CursorAhead);
        }
        let rows = sqlx::query(
            "WITH page AS (
                SELECT revision, table_name, row_identity, row_json
                FROM vrcx_sakura_dataset.changes
                WHERE revision > $1 AND revision <= $2 ORDER BY revision LIMIT $3
             ), sized AS (
                SELECT *, row_number() OVER (ORDER BY revision) AS position,
                    sum(octet_length(table_name)::bigint + octet_length(row_identity)
                         + coalesce(octet_length(row_json), 0) + 128)
                        OVER (ORDER BY revision) AS cumulative_bytes
                 FROM page
             )
             SELECT revision, table_name, row_identity, row_json FROM sized
             WHERE position = 1 OR cumulative_bytes <= $4 ORDER BY revision",
        )
        .bind(after)
        .bind(head)
        .bind(i64::from(limit))
        .bind(PULL_PAGE_BYTES)
        .fetch_all(&mut *tx)
        .await?;
        let records = rows.iter().map(read_record).collect::<Result<_, _>>()?;
        tx.commit().await?;
        Ok(records)
    }

    async fn read_transaction(&self) -> Result<Transaction<'static, Postgres>, StoreError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
            .execute(&mut *tx)
            .await?;
        Ok(tx)
    }
}

enum WorkspaceLock {
    Read,
    Write,
    Backup,
}

async fn read_workspace(
    conn: &mut PgConnection,
    lock: WorkspaceLock,
) -> Result<(String, i64), StoreError> {
    let query = match lock {
        WorkspaceLock::Read =>
            "SELECT workspace_id, current_revision FROM vrcx_sakura_dataset.workspace WHERE singleton",
        WorkspaceLock::Write =>
            "SELECT workspace_id, current_revision FROM vrcx_sakura_dataset.workspace WHERE singleton FOR NO KEY UPDATE",
        WorkspaceLock::Backup =>
            "SELECT workspace_id, current_revision FROM vrcx_sakura_dataset.workspace WHERE singleton FOR KEY SHARE",
    };
    Ok(sqlx::query_as(query).fetch_one(conn).await?)
}

async fn verify_workspace(
    conn: &mut PgConnection,
    workspace: &str,
    lock: WorkspaceLock,
) -> Result<i64, StoreError> {
    let (id, head) = read_workspace(conn, lock).await?;
    if id != workspace {
        return Err(StoreError::EpochMismatch);
    }
    Ok(head)
}

struct PreparedMutation<'a> {
    mutation: &'a DatasetMutation,
    key: Hash,
    request_hash: Hash,
    event: Option<EventObservation>,
}

impl<'a> PreparedMutation<'a> {
    fn new(mutation: &'a DatasetMutation) -> Result<Self, StoreError> {
        let DatasetRow { key, row } = &mutation.row;
        if invalid_text(&mutation.operation_id, 256)
            || mutation
                .source_id
                .as_deref()
                .is_some_and(|source| invalid_text(source, 256))
            || row
                .as_ref()
                .is_some_and(|text| text.is_empty() || text.contains('\0'))
            || mutation.base_revision < 0
        {
            return Err(StoreError::InvalidDatasetRequest(
                "invalid operation ID, row identity, payload, or base revision",
            ));
        }
        let key = key_hash(key)?;
        let mut request_hash = Sha256::new();
        request_hash.update(mutation.base_revision.to_be_bytes());
        request_hash.update(key);
        request_hash.update([u8::from(row.is_some())]);
        if let Some(text) = row {
            request_hash.update(text.as_bytes());
        }
        if let Some(source_id) = &mutation.source_id {
            // Leave old requests' digests intact so a carried-over outbox
            // entry can still retrieve a receipt written by an older app.
            request_hash.update([0]);
            request_hash.update(source_id.as_bytes());
        }
        let event = if mutation.base_revision == 0 && mutation.source_id.is_some() {
            observation(&mutation.row)
        } else {
            None
        };
        Ok(Self {
            mutation,
            key,
            request_hash: request_hash.finalize().into(),
            event,
        })
    }

    fn operation_id(&self) -> &'a str {
        &self.mutation.operation_id
    }
}

fn key_hash(key: &DatasetKey) -> Result<Hash, StoreError> {
    if invalid_text(&key.table, 256) || key.identity.is_empty() || key.identity.contains('\0') {
        return Err(StoreError::InvalidDatasetRequest(
            "invalid table name or row identity",
        ));
    }
    let mut hasher = Sha256::new();
    hasher.update((key.table.len() as u64).to_be_bytes());
    hasher.update(key.table.as_bytes());
    hasher.update(key.identity.as_bytes());
    Ok(hasher.finalize().into())
}

fn invalid_text(text: &str, max_bytes: usize) -> bool {
    text.trim().is_empty() || text.len() > max_bytes || text.contains('\0')
}

struct Receipt {
    hash: Hash,
    outcome: DatasetPushResult,
}

async fn load_records(
    conn: &mut PgConnection,
    keys: &[&[u8]],
) -> Result<HashMap<Hash, DatasetRecord>, StoreError> {
    let rows = sqlx::query(
        "SELECT current.key_sha256, changes.revision, changes.table_name, changes.row_identity, changes.row_json
         FROM vrcx_sakura_dataset.records current
         JOIN vrcx_sakura_dataset.changes changes ON changes.revision = current.revision
         WHERE current.key_sha256 = ANY($1::bytea[])",
    )
    .bind(keys)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| Ok((decode_hash(row, "key_sha256")?, read_record(row)?)))
        .collect()
}

async fn load_receipts(
    conn: &mut PgConnection,
    ids: &[&str],
) -> Result<HashMap<String, Receipt>, StoreError> {
    let rows = sqlx::query(
        "SELECT r.operation_id, r.request_sha256, r.applied, r.coalesced,
                c.revision, c.table_name, c.row_identity, c.row_json
         FROM vrcx_sakura_dataset.receipts r
         LEFT JOIN vrcx_sakura_dataset.changes c ON c.revision = r.result_revision
         WHERE r.operation_id = ANY($1::text[])",
    )
    .bind(ids)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|row| {
            let record = row
                .try_get::<Option<i64>, _>("revision")?
                .map(|_| read_record(row))
                .transpose()?;
            let outcome = if row.try_get("coalesced")? {
                DatasetPushResult::Coalesced(record.ok_or(StoreError::DatasetIntegrity)?)
            } else if row.try_get("applied")? {
                DatasetPushResult::Applied(record.ok_or(StoreError::DatasetIntegrity)?)
            } else {
                DatasetPushResult::Conflict(record)
            };
            Ok((
                row.try_get("operation_id")?,
                Receipt {
                    hash: decode_hash(row, "request_sha256")?,
                    outcome,
                },
            ))
        })
        .collect()
}

async fn save_changes(
    conn: &mut PgConnection,
    changes: &[(Hash, DatasetRecord)],
) -> Result<(), StoreError> {
    let mut revisions = Vec::with_capacity(changes.len());
    let mut keys = Vec::with_capacity(changes.len());
    let mut tables = Vec::with_capacity(changes.len());
    let mut identities = Vec::with_capacity(changes.len());
    let mut payloads = Vec::with_capacity(changes.len());
    for (key, change) in changes {
        revisions.push(change.revision);
        keys.push(&key[..]);
        tables.push(change.row.key.table.as_str());
        identities.push(change.row.key.identity.as_str());
        payloads.push(change.row.row.as_deref());
    }
    sqlx::query(
        "WITH added AS (
            INSERT INTO vrcx_sakura_dataset.changes(revision, key_sha256, table_name, row_identity, row_json)
            SELECT * FROM UNNEST($1::bigint[], $2::bytea[], $3::text[], $4::text[], $5::text[])
            RETURNING key_sha256, revision
         )
         INSERT INTO vrcx_sakura_dataset.records(key_sha256, revision)
         SELECT key_sha256, max(revision) FROM added GROUP BY key_sha256
         ON CONFLICT (key_sha256) DO UPDATE SET revision = EXCLUDED.revision",
    )
    .bind(&revisions)
    .bind(&keys)
    .bind(&tables)
    .bind(&identities)
    .bind(&payloads)
    .execute(conn)
    .await?;
    Ok(())
}

async fn save_receipts(
    conn: &mut PgConnection,
    ids: &[&str],
    receipts: &HashMap<String, Receipt>,
) -> Result<(), StoreError> {
    let mut hashes = Vec::with_capacity(ids.len());
    let mut applied = Vec::with_capacity(ids.len());
    let mut coalesced = Vec::with_capacity(ids.len());
    let mut revisions = Vec::with_capacity(ids.len());
    for id in ids {
        let receipt = &receipts[*id];
        hashes.push(&receipt.hash[..]);
        let (success, merged, revision) = match &receipt.outcome {
            DatasetPushResult::Applied(record) => (true, false, Some(record.revision)),
            DatasetPushResult::Coalesced(record) => (true, true, Some(record.revision)),
            DatasetPushResult::Conflict(record) => {
                (false, false, record.as_ref().map(|record| record.revision))
            }
        };
        applied.push(success);
        coalesced.push(merged);
        revisions.push(revision);
    }
    sqlx::query(
        "INSERT INTO vrcx_sakura_dataset.receipts
             (operation_id, request_sha256, applied, coalesced, result_revision)
         SELECT * FROM UNNEST($1::text[], $2::bytea[], $3::boolean[], $4::boolean[], $5::bigint[])",
    )
    .bind(ids)
    .bind(&hashes)
    .bind(&applied)
    .bind(&coalesced)
    .bind(&revisions)
    .execute(conn)
    .await?;
    Ok(())
}

fn read_record(row: &PgRow) -> Result<DatasetRecord, StoreError> {
    Ok(DatasetRecord {
        revision: row.try_get("revision")?,
        row: DatasetRow {
            key: DatasetKey {
                table: row.try_get("table_name")?,
                identity: row.try_get("row_identity")?,
            },
            row: row.try_get("row_json")?,
        },
    })
}

fn decode_hash(row: &PgRow, column: &str) -> Result<Hash, StoreError> {
    row.try_get::<&[u8], _>(column)?
        .try_into()
        .map_err(|_| StoreError::DatasetIntegrity)
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[test]
    fn browse_resets_and_old_local_deletions_need_explicit_resolution() {
        let row = |first: &str, count: u32| DatasetRow {
            key: DatasetKey {
                table: "browse_history".into(),
                identity: "shared".into(),
            },
            row: Some(serde_json::json!({"first_viewed_at":first, "view_count":count}).to_string()),
        };
        let mut prior = DatasetRecord {
            revision: 4,
            row: row("first", 5),
        };
        let mut update = DatasetMutation {
            operation_id: "visit".into(),
            source_id: None,
            base_revision: 4,
            row: row("first", 6),
        };
        assert!(!resets_local_history(&prior, &update));
        update.row = row("different", 6);
        assert!(resets_local_history(&prior, &update));
        update.row = row("first", 1);
        assert!(resets_local_history(&prior, &update));
        update.row.row = None;
        assert!(resets_local_history(&prior, &update));
        prior.row.key.table = "usrOwner_feed_avatar".into();
        update.row.key = prior.row.key.clone();
        assert!(resets_local_history(&prior, &update));
        update.source_id = Some("reviewed-on-device".into());
        assert!(!resets_local_history(&prior, &update));
    }
}
