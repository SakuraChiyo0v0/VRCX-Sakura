use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;
use serde_json::Value;
use specta::Type;
use vrcx_0_application::profile::OperationGuard;
use vrcx_0_outbound_adapters::dataset_replica::{ApplyReport, DATABASE_FILE_NAME};
use vrcx_0_sync_postgres::dataset::{DedupPair, DedupSnapshot, DEDUP_LIMIT};
use vrcx_0_sync_protocol::dataset::{
    event::{observation, EventObservation, PROFILE_HISTORY_SUFFIX},
    DatasetRecord, DatasetRow,
};

use super::{
    journal::{Binding, Journal, LocalRows},
    local_row,
    transport::DatasetBackend,
    DatasetError, DatasetSyncRuntime, Result,
};

const LEGACY_WINDOW_NS: u64 = 500_000_000;

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DatasetDedupPreview {
    pub token: String,
    pub total: u32,
    pub local: u32,
    pub remote: u32,
    pub has_more: bool,
}

#[derive(Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DatasetDedupResult {
    pub total: u32,
    pub local: u32,
    pub remote: u32,
    pub pending_local: bool,
    pub local_changed: bool,
}

#[derive(Clone, PartialEq, Eq)]
struct Candidate {
    pair: DedupPair,
    keep_local: DatasetRow,
    remove_local: DatasetRow,
}

pub(super) struct DedupPreviewState {
    token: String,
    workspace: String,
    profile_id: String,
    candidates: Vec<Candidate>,
}

struct Observation {
    record: DatasetRecord,
    sources: BTreeSet<String>,
    event: EventObservation,
    eligible: bool,
}

impl DatasetSyncRuntime {
    pub async fn preview_dedup(&self) -> Result<DatasetDedupPreview> {
        let _operation = self.operation.lock().await;
        let (journal, binding, remote) = self.active()?;
        let (_, candidates, has_more) = self
            .dedup_plan(journal, &binding, remote.backend.as_ref())
            .await?;
        let token = uuid::Uuid::new_v4().to_string();
        let total = candidates.len() as u32;
        let local = candidates
            .iter()
            .filter(|item| item.remove_local.row.is_some())
            .count() as u32;
        let remote = candidates
            .iter()
            .filter(|item| item.pair.remove.revision > 0)
            .count() as u32;
        *self
            .dedup_preview
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(DedupPreviewState {
            token: token.clone(),
            workspace: binding.workspace,
            profile_id: binding.profile_id,
            candidates,
        });
        Ok(DatasetDedupPreview {
            token,
            total,
            local,
            remote,
            has_more,
        })
    }

    pub async fn confirm_dedup(&self, token: String) -> Result<DatasetDedupResult> {
        let _operation = self.operation.lock().await;
        let (journal, binding, remote) = self.active()?;
        let preview = self
            .dedup_preview
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
            .filter(|preview| {
                preview.token == token
                    && preview.workspace == binding.workspace
                    && preview.profile_id == binding.profile_id
                    && !preview.candidates.is_empty()
            })
            .ok_or_else(stale)?;
        let _profile_operation = OperationGuard::try_acquire(&self.profile_backup.operation_gate())
            .ok_or_else(|| {
                DatasetError::Context("本机正在备份或恢复，请稍后重新查找重复记录".into())
            })?;
        let (head, candidates, _) = self
            .dedup_plan(journal, &binding, remote.backend.as_ref())
            .await?;
        if candidates != preview.candidates {
            return Err(stale());
        }

        let local_count = candidates
            .iter()
            .filter(|item| item.remove_local.row.is_some())
            .count() as u32;
        let remote_count = candidates
            .iter()
            .filter(|item| item.pair.remove.revision > 0)
            .count() as u32;
        if local_count > 0 {
            self.backup_before_dedup().await?;
        }
        let total = candidates.len() as u32;
        let (before, after, pairs) = local_changes(candidates);
        if !remote
            .backend
            .commit_dedup(&binding.workspace, head, &pairs)
            .await?
        {
            return Err(stale());
        }

        // PostgreSQL is already durable. Any local race or interruption leaves a
        // standard deletion for the next sync, with an exact content check.
        let (local, pending_local, local_changed) = match self.apply(before, after).await {
            Ok(ApplyReport::Applied { changed }) => (local_count, false, changed > 0),
            Ok(_) => (0, true, false),
            Err(error) => {
                tracing::warn!(%error, "local cleanup will be retried by dataset sync");
                (0, true, false)
            }
        };
        Ok(DatasetDedupResult {
            total,
            local,
            remote: remote_count,
            pending_local,
            local_changed,
        })
    }

    async fn dedup_plan(
        &self,
        journal: Journal,
        binding: &Binding,
        remote: &dyn DatasetBackend,
    ) -> Result<(i64, Vec<Candidate>, bool)> {
        self.check_profile(binding).await?;
        let allow_profile_history = journal.uploads(&binding.workspace)?.profile_history;
        let local = self.collect_rows().await?;
        let snapshot = remote.dedup_snapshot(&binding.workspace).await?;
        if snapshot.head < binding.cursor {
            return Err(DatasetError::Context(
                "远程数据库历史已回退，请检查连接".into(),
            ));
        }
        let baseline = journal.baselines()?;
        let conflicts = journal.conflicts()?;
        let blocked = |record: &DatasetRecord, local: Option<&str>| {
            if !allow_profile_history && record.row.key.table.ends_with(PROFILE_HISTORY_SUFFIX) {
                return true;
            }
            let key = &record.row.key;
            conflicts.contains_key(key)
                || baseline.get(key).is_some_and(|base| match local {
                    Some(_) if record.revision == 0 => true,
                    None if base.hash.is_some() => true,
                    _ => false,
                })
        };
        let head = snapshot.head;
        let mut candidates = find_candidates(&local, snapshot, blocked);
        let has_more = candidates.len() > DEDUP_LIMIT;
        candidates.truncate(DEDUP_LIMIT);
        Ok((head, candidates, has_more))
    }

    async fn backup_before_dedup(&self) -> Result<()> {
        let directory = self.app_data.join("dedup-backups");
        let version = self.app_version.clone();
        self.local(move |replica| {
            std::fs::create_dir_all(&directory)?;
            let stage = tempfile::tempdir_in(&directory)?;
            let archive = stage.path().join("snapshot.vrcx0backup");
            let now = chrono::Utc::now();
            let name = format!(
                "before-dedup-{}-{}.vrcx0backup",
                now.format("%Y%m%d-%H%M%S"),
                uuid::Uuid::new_v4()
            );
            replica.create_portable_backup(
                &stage.path().join(DATABASE_FILE_NAME),
                &archive,
                version,
                now.to_rfc3339(),
                super::DatasetUploads::ALL,
            )?;
            std::fs::rename(archive, directory.join(name))?;
            Ok(())
        })
        .await
        .map_err(|_| DatasetError::Context("无法建立去重前的本机备份，清理尚未开始".into()))
    }
}

fn stale() -> DatasetError {
    DatasetError::Context("去重预览已失效或记录有新变化，请重新查找重复记录".into())
}

fn local_changes(candidates: Vec<Candidate>) -> (Vec<DatasetRow>, Vec<DatasetRow>, Vec<DedupPair>) {
    let mut before = Vec::new();
    let mut after = Vec::new();
    let mut pairs = Vec::new();
    for item in candidates {
        if item.remove_local.row.is_some() {
            before.extend([item.keep_local, item.remove_local]);
            after.extend([
                item.pair.keep.row.clone(),
                DatasetRow {
                    key: item.pair.remove.row.key.clone(),
                    row: None,
                },
            ]);
        }
        pairs.push(item.pair);
    }
    (before, after, pairs)
}

fn find_candidates(
    local: &LocalRows,
    snapshot: DedupSnapshot,
    blocked: impl Fn(&DatasetRecord, Option<&str>) -> bool,
) -> Vec<Candidate> {
    let mut by_subject = HashMap::<[u8; 32], Vec<Observation>>::new();
    let mut cloud_keys = BTreeSet::new();
    let mut add = |record: DatasetRecord, sources: BTreeSet<String>| {
        let Some(event) = observation(&record.row) else {
            return;
        };
        let local_row = local.get(&record.row.key).map(String::as_str);
        let eligible = !blocked(&record, local_row)
            && local_row.is_none_or(|local| record.row.row.as_deref() == Some(local));
        by_subject
            .entry(event.subject)
            .or_default()
            .push(Observation {
                record,
                sources,
                event,
                eligible,
            });
    };
    for entry in snapshot.rows {
        cloud_keys.insert(entry.record.row.key.clone());
        add(entry.record, entry.sources.into_iter().collect());
    }
    for (key, data) in local.iter().filter(|(key, _)| !cloud_keys.contains(*key)) {
        add(
            DatasetRecord {
                revision: 0,
                row: DatasetRow {
                    key: key.clone(),
                    row: Some(data.clone()),
                },
            },
            BTreeSet::new(),
        );
    }

    let mut results = BTreeMap::new();
    for group in by_subject.values_mut() {
        group.sort_unstable_by(|left, right| {
            (left.event.observed_at_ns, &left.record.row.key)
                .cmp(&(right.event.observed_at_ns, &right.record.row.key))
        });
        for cluster in group.chunk_by(|left, right| {
            left.event
                .observed_at_ns
                .abs_diff(right.event.observed_at_ns)
                <= left.event.window_ns as u64
        }) {
            let [first, second] = cluster else { continue };
            if !duplicates(first, second) {
                continue;
            }
            let (keep, remove) = if first.record.revision == 0 && second.record.revision > 0 {
                (second, first)
            } else {
                (first, second)
            };
            results.insert(
                remove.record.row.key.clone(),
                Candidate {
                    pair: DedupPair {
                        keep: keep.record.clone(),
                        remove: remove.record.clone(),
                    },
                    keep_local: local_row(local, &keep.record.row.key),
                    remove_local: local_row(local, &remove.record.row.key),
                },
            );
        }
    }
    results.into_values().collect()
}

fn duplicates(left: &Observation, right: &Observation) -> bool {
    if !left.eligible
        || !right.eligible
        || left.event.signature != right.event.signature
        || !left.sources.is_disjoint(&right.sources)
    {
        return false;
    }

    let payload = |row: &DatasetRecord| {
        let mut payload: serde_json::Map<String, Value> =
            serde_json::from_str(row.row.row.as_deref()?).ok()?;
        payload.remove("created_at");
        payload.remove("prior_observed_at");
        Some(payload)
    };
    let (Some(before), Some(after)) = (payload(&left.record), payload(&right.record)) else {
        return false;
    };
    if before != after {
        return false;
    }
    if !left.sources.is_empty() && !right.sources.is_empty() {
        return true;
    }

    // Imported records may predate source tracking. Only use the very short
    // window when the payload independently describes a real state transition.
    let table = &left.record.row.key.table;
    if table.ends_with("_friend_log_history")
        && !matches!(
            before.get("type").and_then(Value::as_str),
            Some("DisplayName" | "TrustLevel")
        )
    {
        return false;
    }
    let change = [
        ("_feed_bio", "previous_bio", "bio"),
        ("_feed_gps", "previous_location", "location"),
        ("_feed_status", "previous_status", "status"),
        (
            "_feed_status",
            "previous_status_description",
            "status_description",
        ),
        (
            "_feed_avatar",
            "previous_current_avatar_image_url",
            "current_avatar_image_url",
        ),
        (
            "_friend_log_history",
            "previous_display_name",
            "display_name",
        ),
        ("_friend_log_history", "previous_trust_level", "trust_level"),
        ("_self_profile_log", "previous_value", "value"),
        (PROFILE_HISTORY_SUFFIX, "previous_value", "value"),
    ];
    left.event
        .observed_at_ns
        .abs_diff(right.event.observed_at_ns)
        <= LEGACY_WINDOW_NS
        && change.iter().any(|(suffix, old, new)| {
            table.ends_with(suffix)
                && before
                    .get(*old)
                    .zip(before.get(*new))
                    .is_some_and(|(old, new)| !old.is_null() && !new.is_null() && old != new)
        })
}
