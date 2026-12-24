use std::collections::{HashMap, HashSet};

use super::{
    key_hash, load_records, read_record, save_changes, verify_workspace, DatasetStore, Hash,
    WorkspaceLock,
};
use crate::StoreError;
use sha2::{Digest, Sha256};
use sqlx::{PgConnection, Row};
use vrcx_0_sync_protocol::dataset::{event::observation, DatasetRecord, DatasetRow};

const TABLE_PATTERN: &str = r"_(feed_(gps|online_offline|status|bio|avatar)|friend_log_history|self_profile_log|app_notification_log|profile_field_history)$";
pub const DEDUP_LIMIT: usize = 512;

pub struct DedupSnapshot {
    pub head: i64,
    pub rows: Vec<DedupRemoteRow>,
    pub controls: Vec<super::collection::Control>,
}

pub struct DedupRemoteRow {
    pub record: DatasetRecord,
    pub sources: Vec<String>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct DedupPair {
    /// Revision zero denotes a row which is currently present only in SQLite.
    pub keep: DatasetRecord,
    pub remove: DatasetRecord,
    pub nas: Option<NasEvidence>,
}

/// Delayed pairs are only eligible with two independent, attributable
/// observations. A matching signature alone never proves an outage.
#[derive(Clone, PartialEq, Eq)]
pub struct NasEvidence {
    pub device: String,
    pub other: String,
    pub confirmed: bool,
}

impl NasEvidence {
    pub fn classify(
        controls: &[super::collection::Control],
        keep: &DatasetRecord,
        remove: &DatasetRecord,
        device: &str,
        other: &str,
    ) -> Option<Self> {
        use vrcx_0_sync_protocol::dataset::{collection::permits_upload, event::RecoveryGap};
        let a = observation(&keep.row)?;
        let b = observation(&remove.row)?;
        let delta = a.observed_at_ns.abs_diff(b.observed_at_ns);
        if device == other
            || device.is_empty()
            || other.is_empty()
            || keep.revision <= 0
            || remove.revision <= 0
            || a.subject != b.subject
            || a.signature != b.signature
            || delta <= a.window_ns as u64
        {
            return None;
        }
        let control = controls.iter().find(|c| {
            c.device == device
                && permits_upload(&c.owner, &keep.row, false)
                && permits_upload(&c.owner, &remove.row, false)
        })?;
        let confirmed = control
            .gap
            .as_deref()
            .and_then(RecoveryGap::parse)
            .is_some_and(|gap| {
                gap.start <= b.observed_at_ns
                    && b.observed_at_ns < a.observed_at_ns
                    && a.observed_at_ns <= gap.end
            });
        if !confirmed && delta > 12 * 3600 * 1_000_000_000 {
            return None;
        }
        Some(Self {
            device: device.into(),
            other: other.into(),
            confirmed,
        })
    }
}

impl DatasetStore {
    pub async fn dedup_snapshot(&self, workspace: &str) -> Result<DedupSnapshot, StoreError> {
        let mut tx = self.read_transaction().await?;
        let head = verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let has_sources = exists(&mut tx, "event_observations").await?;
        let query = if has_sources {
            "SELECT c.revision, c.table_name, c.row_identity, c.row_json,
                 ARRAY(SELECT source_id FROM vrcx_sakura_dataset.event_observations
                    WHERE canonical_key = records.key_sha256) AS sources
             FROM vrcx_sakura_dataset.records records
             JOIN vrcx_sakura_dataset.changes c ON c.revision = records.revision
             WHERE c.table_name ~ $1"
        } else {
            "SELECT c.revision, c.table_name, c.row_identity, c.row_json, ARRAY[]::text[] AS sources
             FROM vrcx_sakura_dataset.records records
             JOIN vrcx_sakura_dataset.changes c ON c.revision = records.revision
             WHERE c.table_name ~ $1"
        };
        let rows = sqlx::query(query)
            .bind(TABLE_PATTERN)
            .fetch_all(&mut *tx)
            .await?
            .iter()
            .map(|row| {
                Ok(DedupRemoteRow {
                    record: read_record(row)?,
                    sources: row.try_get("sources")?,
                })
            })
            .collect::<Result<Vec<_>, StoreError>>()?;
        let controls = super::collection::controls(&mut tx).await?;
        tx.commit().await?;
        Ok(DedupSnapshot {
            head,
            rows,
            controls,
        })
    }

    /// Keep or publish each survivor before retiring its duplicate. All changes
    /// receive normal stream revisions and commit together under the workspace lock.
    pub async fn commit_dedup(
        &self,
        workspace: &str,
        head: i64,
        pairs: &[DedupPair],
    ) -> Result<bool, StoreError> {
        if pairs.is_empty() || pairs.len() > DEDUP_LIMIT {
            return Err(StoreError::InvalidDatasetRequest(
                "invalid duplicate removal batch",
            ));
        }
        let mut keys = HashSet::new();
        let mut edits = Vec::with_capacity(pairs.len());
        for pair in pairs {
            let keep_event = observation(&pair.keep.row).ok_or(StoreError::DatasetIntegrity)?;
            let remove_event = observation(&pair.remove.row).ok_or(StoreError::DatasetIntegrity)?;
            let keep = key_hash(&pair.keep.row.key)?;
            let remove = key_hash(&pair.remove.row.key)?;
            if !keys.insert(keep)
                || !keys.insert(remove)
                || keep_event.subject != remove_event.subject
                || keep_event.signature != remove_event.signature
                || (keep_event
                    .observed_at_ns
                    .abs_diff(remove_event.observed_at_ns)
                    > keep_event.window_ns as u64)
                    != pair.nas.is_some()
            {
                return Err(StoreError::DatasetIntegrity);
            }
            edits.push((keep, remove, pair));
        }
        let mut tx = self.pool.begin().await?;
        let mut revision = verify_workspace(&mut tx, workspace, WorkspaceLock::Write).await?;
        if revision != head {
            return Ok(false);
        }
        let key_refs: Vec<_> = keys.iter().map(|key| key.as_slice()).collect();
        let current = load_records(&mut tx, &key_refs).await?;
        for (keep, remove, pair) in &edits {
            for (key, expected) in [(*keep, &pair.keep), (*remove, &pair.remove)] {
                let actual = current.get(&key);
                let unchanged = if expected.revision == 0 {
                    actual.is_none()
                } else {
                    actual == Some(expected)
                };
                if !unchanged {
                    return Ok(false);
                }
            }
        }

        if pairs.iter().any(|p| p.nas.is_some()) {
            // Source mappings and heartbeats may change without advancing head.
            let controls = super::collection::controls(&mut tx).await?;
            let mut proof = Vec::new();
            for (keep, remove, pair) in &edits {
                let Some(nas) = &pair.nas else { continue };
                if NasEvidence::classify(
                    &controls,
                    &pair.keep,
                    &pair.remove,
                    &nas.device,
                    &nas.other,
                )
                .as_ref()
                    != Some(nas)
                {
                    return Ok(false);
                }
                proof.push((keep.as_slice(), nas.device.as_str()));
                proof.push((remove.as_slice(), nas.other.as_str()));
            }
            let (hashes, sources): (Vec<_>, Vec<_>) = proof.into_iter().unzip();
            let valid: bool = sqlx::query_scalar(
                "SELECT NOT EXISTS (
                   SELECT 1 FROM unnest($1::bytea[], $2::text[]) AS expected(k,src)
                   WHERE ARRAY(SELECT source_id FROM vrcx_sakura_dataset.event_observations
                       WHERE canonical_key=expected.k) <> ARRAY[expected.src])",
            )
            .bind(hashes)
            .bind(sources)
            .fetch_one(&mut *tx)
            .await?;
            if !valid {
                return Ok(false);
            }
        }
        if !exists(&mut tx, "dedup_retirements").await? {
            sqlx::query(
                "CREATE TABLE IF NOT EXISTS vrcx_sakura_dataset.dedup_retirements (
                    revision bigint PRIMARY KEY REFERENCES vrcx_sakura_dataset.changes(revision),
                    former_sha256 bytea NOT NULL CHECK (octet_length(former_sha256) = 32)
                )",
            )
            .execute(&mut *tx)
            .await?;
        }
        let mut changes = Vec::new();
        let mut retired_revisions = Vec::new();
        let mut former_hashes = Vec::<Hash>::new();
        for (keep, remove, pair) in edits {
            if pair.keep.revision == 0 {
                revision = revision
                    .checked_add(1)
                    .ok_or(StoreError::DatasetIntegrity)?;
                changes.push((
                    keep,
                    DatasetRecord {
                        revision,
                        row: pair.keep.row.clone(),
                    },
                ));
            }
            revision = revision
                .checked_add(1)
                .ok_or(StoreError::DatasetIntegrity)?;
            changes.push((
                remove,
                DatasetRecord {
                    revision,
                    row: DatasetRow {
                        key: pair.remove.row.key.clone(),
                        row: None,
                    },
                },
            ));
            retired_revisions.push(revision);
            former_hashes.push(
                Sha256::digest(
                    pair.remove
                        .row
                        .row
                        .as_deref()
                        .ok_or(StoreError::DatasetIntegrity)?,
                )
                .into(),
            );
        }
        save_changes(&mut tx, &changes).await?;
        sqlx::query(
            "INSERT INTO vrcx_sakura_dataset.dedup_retirements
             SELECT * FROM UNNEST($1::bigint[], $2::bytea[])",
        )
        .bind(&retired_revisions)
        .bind(
            former_hashes
                .iter()
                .map(|hash| hash.as_slice())
                .collect::<Vec<_>>(),
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE vrcx_sakura_dataset.workspace SET current_revision = $1 WHERE singleton",
        )
        .bind(revision)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn dedup_retirements(
        &self,
        workspace: &str,
        revisions: &[i64],
    ) -> Result<HashMap<i64, Vec<u8>>, StoreError> {
        let mut tx = self.read_transaction().await?;
        verify_workspace(&mut tx, workspace, WorkspaceLock::Read).await?;
        let rows = if exists(&mut tx, "dedup_retirements").await? {
            sqlx::query_as(
                "SELECT revision, former_sha256 FROM vrcx_sakura_dataset.dedup_retirements
                 WHERE revision = ANY($1::bigint[])",
            )
            .bind(revisions)
            .fetch_all(&mut *tx)
            .await?
        } else {
            Vec::new()
        };
        tx.commit().await?;
        Ok(rows.into_iter().collect())
    }
}

async fn exists(conn: &mut PgConnection, name: &str) -> Result<bool, StoreError> {
    Ok(
        sqlx::query_scalar("SELECT pg_catalog.to_regclass($1) IS NOT NULL")
            .bind(format!("vrcx_sakura_dataset.{name}"))
            .fetch_one(conn)
            .await?,
    )
}
