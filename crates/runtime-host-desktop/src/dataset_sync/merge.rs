use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, TimeDelta, Utc};
use serde_json::{Map, Value};
use vrcx_0_sync_protocol::dataset::{DatasetKey, DatasetRecord, DatasetRow};

use super::journal::{hash, Baseline, Journal, LocalRows, MergeEdit, PendingMerge};
use super::transport::DatasetBackend;
use super::{local_row, ApplyReport, Binding, DatasetSyncRuntime, Result};

const NOTIFICATION_EXPIRY_TOLERANCE: TimeDelta = TimeDelta::seconds(5);
const MERGE_BATCH_LIMIT: usize = 128;

#[derive(Clone, Copy)]
enum MergeKind {
    BrowseHistory,
    FeedDuration,
    ProfileBio,
    Notification,
}

impl MergeKind {
    fn for_table(table: &str) -> Option<Self> {
        if table == "browse_history" {
            Some(Self::BrowseHistory)
        } else if table.ends_with("_feed_gps") || table.ends_with("_feed_online_offline") {
            Some(Self::FeedDuration)
        } else if table.ends_with("_profile_bio") {
            Some(Self::ProfileBio)
        } else if table.ends_with("_notifications_v2") {
            Some(Self::Notification)
        } else {
            None
        }
    }
}

impl DatasetSyncRuntime {
    pub(super) async fn finish_pending_merge(
        &self,
        journal: &mut Journal,
    ) -> Result<(u32, Vec<MergeEdit>)> {
        let Some(batch) = journal.pending_merge()? else {
            return Ok((0, Vec::new()));
        };
        let expected = batch
            .edits
            .iter()
            .map(|edit| edit.expected.clone())
            .collect::<Vec<_>>();
        let merged = batch
            .edits
            .iter()
            .map(|edit| edit.merged.clone())
            .collect::<Vec<_>>();
        let operation_id = batch.operation_id;
        let result = self
            .local(move |replica| replica.apply_merge(&operation_id, &expected, &merged))
            .await?;
        match result {
            ApplyReport::Applied { changed } => {
                // A merged value can still contain local edits. Use the cloud row as
                // baseline so the regular outbox uploads that difference with its CAS.
                let adopted = batch
                    .edits
                    .iter()
                    .map(|edit| edit.remote.clone())
                    .collect::<Vec<_>>();
                journal.complete_merge(&adopted)?;
                Ok((changed, batch.edits))
            }
            ApplyReport::PreconditionFailed { .. } | ApplyReport::MissingDependency { .. } => {
                journal.complete_merge(&[])?;
                Ok((0, Vec::new()))
            }
        }
    }

    pub(super) async fn merge_conflicts(
        &self,
        journal: &mut Journal,
        binding: &Binding,
        remote: &dyn DatasetBackend,
        local: &LocalRows,
        baseline: &HashMap<DatasetKey, Baseline>,
        conflicts: &BTreeMap<DatasetKey, DatasetRecord>,
    ) -> Result<(u32, Vec<MergeEdit>)> {
        let mut edits = Vec::new();
        let controls = journal.cached_controls()?;
        for (key, record) in conflicts {
            // A desktop must not synthesize a new automatic history item
            // (including a longer duration) while the NAS owns this account.
            if controls.iter().any(|c| {
                c.managed
                    && vrcx_0_sync_protocol::dataset::collection::history(
                        &c.owner,
                        &key.table,
                        record.row.row.as_deref(),
                    )
                    .is_some()
            }) {
                continue;
            }
            let Some(kind) = MergeKind::for_table(&key.table) else {
                continue;
            };
            let (Some(current), Some(cloud)) = (local.get(key), record.row.row.as_deref()) else {
                continue;
            };
            if edits.len() == MERGE_BATCH_LIMIT {
                break;
            }
            let merged = if current == cloud {
                Some(current.clone())
            } else {
                let ancestor = if matches!(kind, MergeKind::BrowseHistory) {
                    let Some(base) = baseline.get(key).filter(|base| base.hash.is_some()) else {
                        continue;
                    };
                    remote
                        .browse_baseline(&binding.workspace, key, base.revision, record.revision)
                        .await?
                        .and_then(|base_row| base_row.row.row)
                        .filter(|row| hash(Some(row)) == base.hash)
                } else {
                    None
                };
                merge_rows(kind, current, cloud, ancestor.as_deref(), Utc::now())
            };
            if let Some(merged) = merged {
                edits.push(MergeEdit {
                    expected: local_row(local, key),
                    merged: DatasetRow {
                        key: key.clone(),
                        row: Some(merged),
                    },
                    remote: record.clone(),
                });
            }
        }
        if edits.is_empty() {
            return Ok((0, edits));
        }
        journal.enqueue_merge(&PendingMerge {
            operation_id: uuid::Uuid::new_v4().to_string(),
            edits,
        })?;
        self.finish_pending_merge(journal).await
    }
}

fn object(row: &str) -> Option<Map<String, Value>> {
    serde_json::from_str(row).ok()
}

fn timestamp(row: &Map<String, Value>, name: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(row.get(name)?.as_str()?)
        .ok()
        .map(|time| time.with_timezone(&Utc))
}

fn equal_except(left: &Map<String, Value>, right: &Map<String, Value>, fields: &[&str]) -> bool {
    left.keys().eq(right.keys())
        && left
            .iter()
            .all(|(key, value)| fields.contains(&key.as_str()) || right.get(key) == Some(value))
}

fn merge_rows(
    kind: MergeKind,
    local: &str,
    remote: &str,
    baseline: Option<&str>,
    now: DateTime<Utc>,
) -> Option<String> {
    let local = object(local)?;
    let mut remote = object(remote)?;
    match kind {
        MergeKind::FeedDuration => {
            if !equal_except(&local, &remote, &["time"]) {
                return None;
            }
            let duration = |data: &Map<String, Value>| match data.get("time")? {
                Value::Null => Some(0),
                v => v.as_i64().filter(|time| *time >= 0),
            };
            if duration(&local)? > duration(&remote)? {
                remote.insert("time".into(), local.get("time")?.clone());
            }
        }
        MergeKind::ProfileBio => {
            if !equal_except(&local, &remote, &["checked_at"]) {
                return None;
            }
            if timestamp(&local, "checked_at")? > timestamp(&remote, "checked_at")? {
                remote.insert("checked_at".into(), local.get("checked_at")?.clone());
            }
        }
        MergeKind::Notification => {
            if !equal_except(&local, &remote, &["expires_at"]) {
                return None;
            }
            let left = timestamp(&local, "expires_at")?;
            let right = timestamp(&remote, "expires_at")?;
            if left != right
                && (local.get("seen")?.as_i64()? != 1
                    || left > now
                    || right > now
                    || left.signed_duration_since(right).abs() > NOTIFICATION_EXPIRY_TOLERANCE)
            {
                return None;
            }
            if left < right {
                remote.insert("expires_at".into(), local.get("expires_at")?.clone());
            }
        }
        MergeKind::BrowseHistory => merge_browse_history(&local, &mut remote, &object(baseline?)?)?,
    }
    serde_json::to_string(&remote).ok()
}

fn merge_browse_history(
    local: &Map<String, Value>,
    remote: &mut Map<String, Value>,
    baseline: &Map<String, Value>,
) -> Option<()> {
    let mutable = [
        "title",
        "image_url",
        "view_count",
        "first_viewed_at",
        "last_viewed_at",
    ];
    if !equal_except(local, remote, &mutable) || !equal_except(baseline, remote, &mutable) {
        return None;
    }

    // A recreated or reset row is a different history, even with the same entity key.
    let first = timestamp(baseline, "first_viewed_at")?;
    if timestamp(local, "first_viewed_at")? != first
        || timestamp(remote, "first_viewed_at")? != first
    {
        return None;
    }
    let base_count = baseline.get("view_count")?.as_i64()?;
    let local_count = local.get("view_count")?.as_i64()?;
    let remote_count = remote.get("view_count")?.as_i64()?;
    let base_last = timestamp(baseline, "last_viewed_at")?;
    let left = timestamp(local, "last_viewed_at")?;
    let right = timestamp(remote, "last_viewed_at")?;
    if base_count < 0
        || local_count < base_count
        || remote_count < base_count
        || base_last < first
        || left < base_last
        || right < base_last
    {
        return None;
    }
    let count = remote_count.checked_add(local_count - base_count)?;
    remote.insert("view_count".into(), Value::from(count));
    if left > right {
        remote.insert(
            "last_viewed_at".into(),
            local.get("last_viewed_at")?.clone(),
        );
    }

    for field in ["title", "image_url"] {
        let l = local.get(field)?.as_str()?;
        let r = remote.get(field)?.as_str()?;
        let base = baseline.get(field)?.as_str()?;
        if !l.is_empty() && (r.is_empty() || (l != base && (r == base || left > right))) {
            remote.insert(field.into(), Value::from(l));
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn time(value: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(value)
            .unwrap()
            .with_timezone(&Utc)
    }

    #[test]
    fn exact_event_keys_merge_only_duration_differences_in_either_order() {
        let a = json!({"time":0,"location":"same"}).to_string();
        let b = json!({"time":1800000,"location":"same"}).to_string();
        let changed = json!({"time":1800000,"location":"different"}).to_string();
        let merge = |left: &str, right: &str| {
            merge_rows(MergeKind::FeedDuration, left, right, None, Utc::now())
        };
        assert_eq!(merge(&a, &b), Some(b.clone()));
        assert_eq!(merge(&b, &a), Some(b));
        assert!(merge(&a, &changed).is_none());
    }

    #[test]
    fn profile_refresh_merges_only_when_contents_match() {
        let local = json!({"user_id":"user","bio":"same","bio_links":"[]","checked_at":"2026-12-11T18:00:00Z"});
        let mut remote = local.clone();
        remote["checked_at"] = json!("2026-12-09T10:00:00Z");
        let now = time("2026-12-12T00:00:00Z");
        assert_eq!(
            merge_rows(
                MergeKind::ProfileBio,
                &local.to_string(),
                &remote.to_string(),
                None,
                now
            ),
            Some(local.to_string())
        );
        remote["bio"] = json!("other");
        assert!(merge_rows(
            MergeKind::ProfileBio,
            &local.to_string(),
            &remote.to_string(),
            None,
            now
        )
        .is_none());
    }

    #[test]
    fn notification_tolerance_preserves_material_changes() {
        let local = json!({"id":"notification","message":"same","seen":1,"expires_at":"2026-12-10T12:00:00Z"});
        let mut remote = local.clone();
        remote["expires_at"] = json!("2026-12-10T12:00:05Z");
        let now = time("2026-12-11T12:00:00Z");
        assert_eq!(
            merge_rows(
                MergeKind::Notification,
                &local.to_string(),
                &remote.to_string(),
                None,
                now
            ),
            Some(local.to_string())
        );
        assert!(merge_rows(
            MergeKind::Notification,
            &local.to_string(),
            &remote.to_string(),
            None,
            time("2026-12-10T12:00:01Z"),
        )
        .is_none());
        remote["expires_at"] = json!("2026-12-10T12:00:05.001Z");
        assert!(merge_rows(
            MergeKind::Notification,
            &local.to_string(),
            &remote.to_string(),
            None,
            now
        )
        .is_none());
        remote["expires_at"] = json!("2026-12-10T12:00:01Z");
        remote["seen"] = json!(0);
        assert!(merge_rows(
            MergeKind::Notification,
            &local.to_string(),
            &remote.to_string(),
            None,
            now
        )
        .is_none());
    }

    #[test]
    fn browse_counts_require_shared_history_and_monotonicity() {
        let base = json!({"entity_id":"user","view_count":4,"title":"Title","image_url":"image","first_viewed_at":"2026-12-09T10:00:00Z","last_viewed_at":"2026-12-10T10:00:00Z"});
        let mut local = base.clone();
        local["view_count"] = json!(6);
        local["last_viewed_at"] = json!("2026-12-10T18:00:00Z");
        let mut remote = base.clone();
        remote["view_count"] = json!(13);
        remote["last_viewed_at"] = json!("2026-12-11T14:00:00Z");
        remote["image_url"] = json!("");
        let now = time("2026-12-12T00:00:00Z");
        let merge = |l: &Value, r: &Value, base: Option<&Value>| {
            merge_rows(
                MergeKind::BrowseHistory,
                &l.to_string(),
                &r.to_string(),
                base.map(Value::to_string).as_deref(),
                now,
            )
            .map(|row| serde_json::from_str::<Value>(&row).unwrap())
        };
        let merged = merge(&local, &remote, Some(&base)).unwrap();
        assert_eq!(merged["view_count"], 15);
        assert_eq!(merged["last_viewed_at"], remote["last_viewed_at"]);
        assert_eq!(merged["image_url"], base["image_url"]);
        assert!(merge(&local, &remote, None).is_none());
        local["view_count"] = json!(3);
        assert!(merge(&local, &remote, Some(&base)).is_none());
        local["view_count"] = json!(6);
        local["first_viewed_at"] = json!("2026-12-10T18:00:00Z");
        assert!(merge(&local, &remote, Some(&base)).is_none());
    }
}
