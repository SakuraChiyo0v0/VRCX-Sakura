use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::transport::DatasetBackend;
use super::DatasetUploads;
use vrcx_0_outbound_adapters::dataset_replica::{
    dependency_rank, ApplyReport, LocalDatasetReplica,
};
use vrcx_0_sync_protocol::dataset::event::{observation, valid_coalescence};
use vrcx_0_sync_protocol::dataset::{
    DatasetKey, DatasetMutation, DatasetPushResult, DatasetRecord, DatasetRow,
};

use super::journal::{hash, Baseline, Binding, Journal, LocalRows};
use super::{
    local_row, DatasetConflict, DatasetError, DatasetResolution, DatasetStatus, DatasetSyncRuntime,
    Result,
};

const PULL_LIMIT: u32 = 256;
const PUSH_LIMIT: usize = 128;
const PUSH_BYTES: usize = 8 * 1024 * 1024;
const MAX_PUSH_BATCHES: usize = 160;

struct PullPage {
    records: Vec<DatasetRecord>,
    retired: HashMap<i64, Vec<u8>>,
}

impl DatasetSyncRuntime {
    pub async fn sync_now(&self) -> Result<DatasetStatus> {
        let _operation = self.operation.lock().await;
        if !self.has_connection() {
            return self.status_view(0);
        }
        let (mut journal, binding, remote) = self.active()?;
        if binding.paused {
            return self.status_view(0);
        }
        let mut applied = 0;
        let result = self
            .exchange(
                &mut journal,
                &binding,
                remote.backend.as_ref(),
                &mut applied,
                None,
            )
            .await;
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) =
            result.err().map(|error| error.to_string());
        self.status_view(applied)
    }

    pub(super) async fn check_profile(&self, binding: &Binding) -> Result<()> {
        let profile_id = self.local(LocalDatasetReplica::profile_id).await?;
        if profile_id.as_deref() != Some(binding.profile_id.as_str()) {
            return Err(DatasetError::Context(
                "本地数据库已恢复或更换，请重新测试连接并核对合并".into(),
            ));
        }
        Ok(())
    }

    pub(super) async fn exchange(
        &self,
        journal: &mut Journal,
        binding: &Binding,
        remote: &dyn DatasetBackend,
        applied: &mut u32,
        freezing: Option<&str>,
    ) -> Result<()> {
        self.check_profile(binding).await?;
        let roles = self.collection_roles(journal, binding, remote).await?;
        let mut head = remote.head(&binding.workspace).await?;
        let mut cursor = binding.cursor;
        if cursor > head || roles.remote.iter().any(|control| control.cutoff > head) {
            return Err(DatasetError::Context(
                "远程数据库历史已回退，请检查备份及连接地址".into(),
            ));
        }
        let recoveries = self.recover_history(binding, &roles.remote, remote).await?;
        if !recoveries.is_empty() {
            // Pull the canonical rows, including other clients' observations,
            // in this cycle. The normal merge is the sole local history writer.
            head = remote.head(&binding.workspace).await?;
        }

        let (recovered, _) = self.finish_pending_merge(journal).await?;
        *applied = applied.saturating_add(recovered);

        // A restart or a lost response must replay the original operation IDs
        // before pulling. Otherwise our own committed changes can look foreign.
        *applied = applied.saturating_add(
            self.send_batch(journal, &binding.workspace, remote, &roles, None)
                .await?,
        );
        let mut local = self.collect_rows().await?;
        let mut baseline = journal.baselines()?;
        let mut conflicts = journal.conflicts()?;

        while cursor < head {
            let page = remote.pull(&binding.workspace, cursor, PULL_LIMIT).await?;
            let page: Vec<_> = page
                .into_iter()
                .take_while(|record| record.revision <= head)
                .collect();
            let revisions: Vec<_> = page
                .iter()
                .filter(|record| record.row.row.is_none() && local.contains_key(&record.row.key))
                .map(|record| record.revision)
                .collect();
            let retired = if revisions.is_empty() {
                HashMap::new()
            } else {
                remote
                    .dedup_retirements(&binding.workspace, &revisions)
                    .await?
            };
            cursor = self
                .merge_page(
                    journal,
                    &mut local,
                    &mut baseline,
                    &mut conflicts,
                    PullPage {
                        records: page,
                        retired,
                    },
                    applied,
                )
                .await?;
        }

        // Until the canonical revision is on this desktop the queue is the
        // user's only readable copy. A failed pull simply replays the same ids.
        for recovery in recoveries {
            if cursor < recovery.revision {
                return Err(DatasetError::Context(
                    "尚未拉取到本机暂存对应的历史版本".into(),
                ));
            }
            self.db
                .acknowledge_standby(&recovery.scope, &recovery.receipts)?;
            self.collection_changed
                .store(true, std::sync::atomic::Ordering::Release);
        }

        let (merged, adopted) = self
            .merge_conflicts(journal, binding, remote, &local, &baseline, &conflicts)
            .await?;
        *applied = applied.saturating_add(merged);
        for edit in adopted {
            let key = edit.merged.key;
            if let Some(value) = edit.merged.row {
                local.insert(key.clone(), value);
            }
            conflicts.remove(&key);
            baseline.insert(
                key,
                Baseline {
                    revision: edit.remote.revision,
                    hash: hash(edit.remote.row.row.as_deref()),
                },
            );
        }
        let uploads = journal.uploads(&binding.workspace)?;
        let pruned = baseline
            .iter()
            .filter(|(key, base)| {
                base.hash.is_some()
                    && local_pruning(key)
                    && !local.contains_key(*key)
                    && !conflicts.contains_key(*key)
            })
            .map(|(key, _)| key)
            .collect::<Vec<_>>();
        journal.forget_local_history(&pruned)?;
        let mut mutations = changes(&local, &baseline, &conflicts, &binding.profile_id, uploads);
        let held = journal.held_keys()?;
        let mut excluded = Vec::new();
        let mut mutations = mutations
            .by_ref()
            .filter(|m| {
                if held.contains(&m.row.key) {
                    return false;
                }
                if let Some(owner) = roles.reserved(&m.row) {
                    excluded.push((owner, m.clone()));
                    return false;
                }
                true
            })
            .peekable();
        for _ in 0..MAX_PUSH_BATCHES {
            let batch = next_batch(&mut mutations);
            if batch.is_empty() {
                break;
            }
            journal.enqueue(&batch)?;
            *applied = applied.saturating_add(
                self.send_batch(
                    journal,
                    &binding.workspace,
                    remote,
                    &roles,
                    Some(&mut local),
                )
                .await?,
            );
        }
        let remaining = mutations.count();
        journal.hold(excluded, false)?;
        self.finish_control(journal, &roles, cursor, freezing)?;
        journal.complete_cycle(remaining)?;
        Ok(())
    }

    async fn merge_page(
        &self,
        journal: &mut Journal,
        local: &mut LocalRows,
        baseline: &mut HashMap<DatasetKey, Baseline>,
        conflicts: &mut BTreeMap<DatasetKey, DatasetRecord>,
        page: PullPage,
        applied: &mut u32,
    ) -> Result<i64> {
        let cursor = page
            .records
            .last()
            .map(|record| record.revision)
            .ok_or_else(|| {
                DatasetError::Context("远程同步历史缺少记录，已暂停当前同步轮次".into())
            })?;
        let latest: BTreeMap<_, _> = page
            .records
            .into_iter()
            .map(|record| (record.row.key.clone(), record))
            .collect();
        let mut successes = Vec::with_capacity(latest.len());
        let mut local_edits = Vec::new();
        let mut remote_edits = Vec::new();
        let mut unresolved = Vec::new();
        for (key, record) in latest {
            let base = baseline.get(&key);
            let current = local.get(&key).map(String::as_str);
            let current_hash = hash(current);
            let retired_copy = record.row.row.is_none()
                && page
                    .retired
                    .get(&record.revision)
                    .is_some_and(|prior| current_hash.as_ref() == Some(prior));
            if base.is_some_and(|base| record.revision <= base.revision)
                || conflicts.get(&key).is_some_and(|old| {
                    record.revision < old.revision
                        || (record.revision == old.revision && !retired_copy)
                })
            {
                continue;
            }

            if current == record.row.row.as_deref() {
                successes.push(record);
            } else if retired_copy
                || (!conflicts.contains_key(&key)
                    && (current_hash == base.and_then(|base| base.hash.clone())
                        || (current.is_none() && local_pruning(&key))))
            {
                local_edits.push(local_row(local, &key));
                remote_edits.push(record.row.clone());
                successes.push(record);
            } else {
                unresolved.push(record);
            }
        }
        while !remote_edits.is_empty() {
            match self
                .apply(local_edits.clone(), remote_edits.clone())
                .await?
            {
                ApplyReport::MissingDependency { key } => {
                    // A pending parent conflict must not block the rest of the workspace.
                    let index = successes
                        .iter()
                        .position(|value| value.row.key == key)
                        .ok_or(DatasetError::Local)?;
                    unresolved.push(successes.swap_remove(index));
                    local_edits.retain(|record| record.key != key);
                    remote_edits.retain(|record| record.key != key);
                }
                outcome => {
                    *applied = applied.saturating_add(require_apply(outcome)?);
                    break;
                }
            }
        }
        journal.pulled(cursor, &successes, &unresolved)?;
        for row in remote_edits {
            if let Some(value) = row.row {
                local.insert(row.key, value);
            } else {
                local.remove(&row.key);
            }
        }
        for record in successes {
            conflicts.remove(&record.row.key);
            baseline.insert(
                record.row.key,
                Baseline {
                    revision: record.revision,
                    hash: hash(record.row.row.as_deref()),
                },
            );
        }
        for record in unresolved {
            conflicts.insert(record.row.key.clone(), record);
        }
        Ok(cursor)
    }

    pub async fn conflicts(&self, offset: u32) -> Result<Vec<DatasetConflict>> {
        let _operation = self.operation.lock().await;
        if !self.journal_path.exists() {
            return Ok(Vec::new());
        }
        let journal = Journal::open(&self.journal_path)?;
        let conflicts = journal.conflict_page(offset, 20)?;
        if conflicts.is_empty() {
            return Ok(Vec::new());
        }
        let uploads = journal
            .binding()?
            .map(|b| journal.uploads(&b.workspace))
            .transpose()?
            .unwrap_or_default();
        let controls = journal.cached_controls()?;
        let page = conflicts
            .values()
            .map(|r| r.row.clone())
            .collect::<Vec<_>>();
        let local = self.local(move |db| db.lookup_conflicts(&page)).await?;
        Ok(conflicts
            .into_iter()
            .map(|(key, remote)| {
                let left = local.get(&key).map(String::as_str);
                let right = remote.row.row.as_deref();
                let label = left
                    .or(right)
                    .and_then(|source| conflict_label(&key.table, source));
                DatasetConflict {
                    revision: conflict_revision(remote.revision, left),
                    label,
                    allow_local: uploads.allows(&key.table)
                        && !controls.iter().any(|c| {
                            c.managed
                                && vrcx_0_sync_protocol::dataset::collection::history(
                                    &c.owner,
                                    &key.table,
                                    left.or(right),
                                )
                                .is_some()
                        }),
                    local_preview: left.map(|value| summarize(&key.table, value)),
                    remote_preview: right.map(|value| summarize(&key.table, value)),
                    dataset: key.table,
                    key: key.identity,
                }
            })
            .collect())
    }

    pub async fn resolve(
        &self,
        dataset: String,
        key: String,
        revision: String,
        choice: DatasetResolution,
    ) -> Result<DatasetStatus> {
        let _operation = self.operation.lock().await;
        let (mut journal, binding, remote) = self.active()?;
        self.check_profile(&binding).await?;
        let roles = self
            .collection_roles(&mut journal, &binding, remote.backend.as_ref())
            .await?;
        let (recovered, _) = self.finish_pending_merge(&mut journal).await?;
        self.send_batch(
            &mut journal,
            &binding.workspace,
            remote.backend.as_ref(),
            &roles,
            None,
        )
        .await?;
        let key = DatasetKey {
            table: dataset,
            identity: key,
        };
        if matches!(choice, DatasetResolution::Local)
            && !journal.uploads(&binding.workspace)?.allows(&key.table)
        {
            return Err(DatasetError::Context(
                "此类数据已停止上传，启用后再选择本地版本。".into(),
            ));
        }
        let record = journal
            .conflicts()?
            .remove(&key)
            .ok_or_else(conflict_changed)?;
        let hint = record.row.clone();
        let local = self.local(move |db| db.lookup_conflicts(&[hint])).await?;
        let current = local_row(&local, &key);
        if revision != conflict_revision(record.revision, current.row.as_deref())
            || remote
                .backend
                .record(&binding.workspace, &key)
                .await?
                .as_ref()
                != Some(&record)
        {
            return Err(conflict_changed());
        }
        let applied = match choice {
            DatasetResolution::Remote => {
                let result = self.apply(vec![current], vec![record.row.clone()]).await?;
                let applied = require_apply(result)?;
                journal.resolve(&record)?;
                applied
            }
            DatasetResolution::Local => {
                if roles.reserved(&current).is_some() {
                    return Err(DatasetError::Context(
                        "好友历史已由 NAS 托管，请使用远端版本".into(),
                    ));
                }
                let mut mutation = mutation(current, record.revision);
                if local_pruning(&key) {
                    // Unlike a background scan, this is an explicit choice of the
                    // local history made against a checked remote revision.
                    mutation.source_id = Some(binding.profile_id.clone());
                }
                journal.enqueue(&[mutation])?;
                self.send_batch(
                    &mut journal,
                    &binding.workspace,
                    remote.backend.as_ref(),
                    &roles,
                    None,
                )
                .await?;
                0
            }
        };
        self.status_view(applied.saturating_add(recovered))
    }
}

fn conflict_changed() -> DatasetError {
    DatasetError::Context("冲突内容已变化，请刷新后再选择".into())
}

fn conflict_revision(revision: i64, local: Option<&str>) -> String {
    use std::fmt::Write as _;
    let mut token = revision.to_string();
    token.push(':');
    if let Some(digest) = hash(local) {
        for byte in digest {
            let _ = write!(token, "{byte:02x}");
        }
    }
    token
}

fn conflict_label(table: &str, value: &str) -> Option<String> {
    let row: serde_json::Value = serde_json::from_str(value).ok()?;
    let fields: &[&str] = match table {
        "configs" => &["key"],
        "memos" => &["user_id"],
        "world_memos" => &["world_id"],
        "avatar_memos" => &["avatar_id"],
        _ => &["title", "display_name", "created_at", "user_id", "id"],
    };
    fields
        .iter()
        .find_map(|field| row.get(*field)?.as_str().map(str::to_owned))
}

fn summarize(table: &str, value: &str) -> String {
    let Ok(row) = serde_json::from_str::<serde_json::Value>(value) else {
        return "…".into();
    };
    // Config values are restricted to the portable allow-list. Show the complete
    // preference without leaking arbitrary keys or account IDs in list preferences.
    if table == "configs" {
        let key = row["key"].as_str().unwrap_or_default();
        if !vrcx_0_outbound_adapters::dataset_replica::portable_config_key(key) {
            return "•••".into();
        }
        let setting = row["value"].as_str().unwrap_or_default();
        if key.contains("hiddenusers") || key.ends_with("byuser") {
            return setting
                .split_inclusive(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                .map(|part| {
                    if part.starts_with("usr_") && part.len() > 12 && part.is_ascii() {
                        format!("usr_•••{}", &part[part.len() - 6..])
                    } else {
                        part.to_owned()
                    }
                })
                .collect();
        }
        return setting.to_owned();
    }
    if matches!(table, "memos" | "world_memos" | "avatar_memos") {
        if let Some(memo) = row["memo"].as_str() {
            return memo.to_owned();
        }
    }
    serde_json::to_string_pretty(&row).unwrap_or_else(|_| "…".into())
}

fn require_apply(result: ApplyReport) -> Result<u32> {
    match result {
        ApplyReport::Applied { changed } => Ok(changed),
        ApplyReport::PreconditionFailed { .. } => Err(DatasetError::Context(
            "同步期间本机有新改动，将在下一轮重新比较".into(),
        )),
        ApplyReport::MissingDependency { key } => Err(DatasetError::Context(format!(
            "同步记录缺少关联数据，请先核对冲突：{}",
            key.table
        ))),
    }
}

fn mutation(row: DatasetRow, base_revision: i64) -> DatasetMutation {
    DatasetMutation {
        operation_id: uuid::Uuid::new_v4().to_string(),
        base_revision,
        row,
        source_id: None,
    }
}

// Retention and the browse history UI remove records on this device only.
// An explicit conflict resolution or a dedup retirement uses its own path.
fn local_pruning(key: &DatasetKey) -> bool {
    key.table == "browse_history" || key.table.ends_with("_feed_avatar")
}

fn changes(
    local: &LocalRows,
    baseline: &HashMap<DatasetKey, Baseline>,
    conflicts: &BTreeMap<DatasetKey, DatasetRecord>,
    profile_id: &str,
    uploads: DatasetUploads,
) -> std::iter::Peekable<impl Iterator<Item = DatasetMutation>> {
    let upserts = local.iter().filter_map(|(key, value)| {
        let base = baseline.get(key);
        let digest = hash(Some(value));
        (!conflicts.contains_key(key) && base.is_none_or(|base| base.hash != digest)).then(|| {
            (
                key,
                Some(value.as_str()),
                base.map_or(0, |base| base.revision),
            )
        })
    });
    let removals = baseline.iter().filter_map(|(key, base)| {
        (base.hash.is_some()
            && !local_pruning(key)
            && !local.contains_key(key)
            && !conflicts.contains_key(key))
        .then_some((key, None, base.revision))
    });
    let mut mutations: Vec<_> = upserts
        .chain(removals)
        .filter(|(key, _, _)| uploads.allows(&key.table))
        .map(|(key, value, revision)| {
            let mut change = mutation(
                DatasetRow {
                    key: key.clone(),
                    row: value.map(str::to_owned),
                },
                revision,
            );
            if revision == 0 && observation(&change.row).is_some() {
                change.source_id = Some(profile_id.to_owned());
            }
            change
        })
        .collect();
    mutations.sort_unstable_by(|left, right| {
        dependency_rank(&left.row)
            .cmp(&dependency_rank(&right.row))
            .then_with(|| left.row.key.cmp(&right.row.key))
    });
    mutations.into_iter().peekable()
}

fn next_batch(
    mutations: &mut std::iter::Peekable<impl Iterator<Item = DatasetMutation>>,
) -> Vec<DatasetMutation> {
    let mut batch = Vec::new();
    let mut bytes = 0usize;
    while batch.len() < PUSH_LIMIT {
        let Some(next) = mutations.peek() else { break };
        let size = next.row.key.identity.len() + next.row.row.as_ref().map_or(0, String::len);
        if !batch.is_empty() && bytes.saturating_add(size) > PUSH_BYTES {
            break;
        }
        bytes = bytes.saturating_add(size);
        batch.extend(mutations.next());
    }
    batch
}

impl DatasetSyncRuntime {
    async fn send_batch(
        &self,
        journal: &mut Journal,
        workspace: &str,
        remote: &dyn DatasetBackend,
        roles: &super::collector::Roles,
        local: Option<&mut LocalRows>,
    ) -> Result<u32> {
        // Older builds may have queued conversations before the per-workspace opt-in existed.
        let uploads = journal.uploads(workspace)?;
        let mut batch = journal.outbox()?;
        if batch
            .iter()
            .any(|item| !uploads.allows(&item.row.key.table))
        {
            journal.set_uploads(workspace, uploads)?;
            batch.retain(|item| uploads.allows(&item.row.key.table));
        }
        if batch.is_empty() {
            return Ok(0);
        }
        let stale: Vec<_> = batch
            .iter()
            .filter_map(|m| roles.reserved(&m.row).map(|owner| (owner, m.clone())))
            .collect();
        if !stale.is_empty() {
            journal.hold(stale, true)?;
            batch.retain(|m| roles.reserved(&m.row).is_none());
            if batch.is_empty() {
                return Ok(0);
            }
        }
        let results = remote.push(workspace, &batch, &roles.remote).await?;
        if results.len() != batch.len() {
            return Err(DatasetError::Context("远端同步回执数量无效".into()));
        }
        let mut successes = Vec::new();
        let mut conflicts = Vec::new();
        let mut coalesced = Vec::new();
        for (result, mutation) in results.into_iter().zip(batch) {
            match result {
                DatasetPushResult::Applied(record) if record.row == mutation.row => {
                    successes.push(record);
                }
                DatasetPushResult::Coalesced(record) if valid_coalescence(&mutation, &record) => {
                    coalesced.push((mutation.row, record));
                }
                DatasetPushResult::Conflict(Some(record)) if record.row.key == mutation.row.key => {
                    if record.row == mutation.row {
                        successes.push(record);
                    } else {
                        conflicts.push(record);
                    }
                }
                _ => return Err(DatasetError::Context("远端同步回执记录无效".into())),
            }
        }

        let changed = if coalesced.is_empty() {
            0
        } else {
            let mut recovered;
            let local = match local {
                Some(local) => local,
                None => {
                    recovered = self.collect_rows().await?;
                    &mut recovered
                }
            };
            let (baseline, unresolved) = journal.event_state(
                coalesced
                    .iter()
                    .flat_map(|(source, record)| [&source.key, &record.row.key]),
            )?;
            let (expected, desired) = coalesced_edits(local, &baseline, &unresolved, &coalesced);
            let changed = if desired.is_empty() {
                0
            } else {
                require_apply(self.apply(expected, desired.clone()).await?)?
            };
            for row in desired {
                if let Some(value) = row.row {
                    local.insert(row.key, value);
                } else {
                    local.remove(&row.key);
                }
            }
            // Commit checked profile edits first. The outbox preserves the source
            // payload until the acknowledgement saves its local alias archive.
            successes.extend(
                coalesced
                    .iter()
                    .map(|(_, record)| record)
                    .filter(|record| !unresolved.contains(&record.row.key))
                    .cloned(),
            );
            changed
        };
        journal.acknowledge(&successes, &conflicts, &coalesced)?;
        Ok(changed)
    }
}

fn coalesced_edits(
    local: &LocalRows,
    baseline: &HashMap<DatasetKey, Baseline>,
    unresolved: &BTreeSet<DatasetKey>,
    records: &[(DatasetRow, DatasetRecord)],
) -> (Vec<DatasetRow>, Vec<DatasetRow>) {
    let mut targets = BTreeMap::<&DatasetKey, &DatasetRecord>::new();
    for (_, record) in records {
        let target = targets.entry(&record.row.key).or_insert(record);
        if record.revision > target.revision {
            *target = record;
        }
    }

    let mut edits = BTreeMap::new();
    for (source, _) in records {
        if targets.contains_key(&source.key)
            || baseline
                .get(&source.key)
                .is_some_and(|base| base.hash.is_some())
            || unresolved.contains(&source.key)
            || local.get(&source.key) != source.row.as_ref()
        {
            continue;
        }
        edits.insert(
            source.key.clone(),
            DatasetRow {
                key: source.key.clone(),
                row: None,
            },
        );
    }
    for (key, record) in targets {
        let current = local_row(local, key);
        let preserve_current = unresolved.contains(key)
            || match baseline.get(key) {
                Some(base) => {
                    base.revision > record.revision || hash(current.row.as_deref()) != base.hash
                }
                None => current.row.is_some(),
            };
        // A no-op target comparison guards the source deletion against concurrent
        // changes, including replacement of a previously pulled canonical row.
        let desired = if preserve_current {
            current
        } else {
            record.row.clone()
        };
        edits.insert(key.clone(), desired);
    }
    let desired: Vec<_> = edits.into_values().collect();
    let expected = desired
        .iter()
        .map(|row| local_row(local, &row.key))
        .collect();
    (expected, desired)
}

#[cfg(test)]
mod upload_scope_tests {
    use super::*;

    #[test]
    fn upload_permissions_block_inserts_and_deletes() {
        let mut local = LocalRows::new();
        let mut base = HashMap::new();
        for table in [
            "assistant_session",
            "assistant_message",
            "world_memos",
            "usrA_notes",
            "dataset_sync_usrA_profile_field_history",
        ] {
            local.insert(
                DatasetKey {
                    table: table.into(),
                    identity: "new".into(),
                },
                "local".into(),
            );
            base.insert(
                DatasetKey {
                    table: table.into(),
                    identity: "old".into(),
                },
                Baseline {
                    revision: 1,
                    hash: Some(vec![42]),
                },
            );
        }
        assert_eq!(
            changes(
                &local,
                &base,
                &BTreeMap::new(),
                "profile",
                DatasetUploads {
                    memos: false,
                    ..Default::default()
                }
            )
            .count(),
            0
        );
        assert_eq!(
            changes(
                &local,
                &base,
                &BTreeMap::new(),
                "profile",
                DatasetUploads::ALL
            )
            .count(),
            10
        );
    }

    #[test]
    fn conflict_summaries_identify_settings_and_keep_the_end_of_notes() {
        let preference = r#"{"key":"config:vrcx_applanguage","value":"zh_CN"}"#;
        assert_eq!(
            conflict_label("configs", preference).as_deref(),
            Some("config:vrcx_applanguage")
        );
        assert_eq!(summarize("configs", preference), "zh_CN");
        assert_eq!(
            summarize("configs", r#"{"key":"privateKey","value":"secret"}"#),
            "•••"
        );
        let text = format!("{} important edit", "x".repeat(700));
        assert_eq!(
            summarize("memos", &serde_json::json!({"memo":text}).to_string()),
            text
        );
    }
}
