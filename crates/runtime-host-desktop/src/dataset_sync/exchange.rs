use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::transport::DatasetBackend;
use vrcx_0_outbound_adapters::dataset_replica::{
    dependency_rank, ApplyReport, LocalDatasetReplica,
};
use vrcx_0_sync_protocol::dataset::event::{observation, PROFILE_HISTORY_SUFFIX};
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

    async fn exchange(
        &self,
        journal: &mut Journal,
        binding: &Binding,
        remote: &dyn DatasetBackend,
        applied: &mut u32,
    ) -> Result<()> {
        self.check_profile(binding).await?;
        let head = remote.head(&binding.workspace).await?;
        let mut cursor = binding.cursor;
        if cursor > head {
            return Err(DatasetError::Context(
                "远程数据库历史已回退，请检查备份及连接地址".into(),
            ));
        }

        let (recovered, _) = self.finish_pending_merge(journal).await?;
        *applied = applied.saturating_add(recovered);

        // A restart or a lost response must replay the original operation IDs
        // before pulling. Otherwise our own committed changes can look foreign.
        *applied = applied.saturating_add(
            self.send_batch(journal, &binding.workspace, remote, None)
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
        let allow_profile_history = journal.profile_history_upload_enabled(&binding.workspace)?;
        let mut mutations = changes(
            &local,
            &baseline,
            &conflicts,
            &binding.profile_id,
            allow_profile_history,
        );
        for _ in 0..MAX_PUSH_BATCHES {
            let batch = next_batch(&mut mutations);
            if batch.is_empty() {
                break;
            }
            journal.enqueue(&batch)?;
            *applied = applied.saturating_add(
                self.send_batch(journal, &binding.workspace, remote, Some(&mut local))
                    .await?,
            );
        }
        journal.complete_cycle(mutations.count())?;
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
                    && current_hash == base.and_then(|base| base.hash.clone()))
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

    pub async fn conflicts(&self) -> Result<Vec<DatasetConflict>> {
        let _operation = self.operation.lock().await;
        if !self.journal_path.exists() {
            return Ok(Vec::new());
        }
        let journal = Journal::open(&self.journal_path)?;
        let conflicts = journal.conflicts()?;
        if conflicts.is_empty() {
            return Ok(Vec::new());
        }
        let local = self.collect_rows().await?;
        Ok(conflicts
            .into_iter()
            .map(|(key, remote)| {
                let left = local.get(&key).map(String::as_str);
                DatasetConflict {
                    revision: conflict_revision(remote.revision, left),
                    local_preview: left.map(|value| summarize(&key.table, value)),
                    remote_preview: remote
                        .row
                        .row
                        .as_deref()
                        .map(|value| summarize(&key.table, value)),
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
        let (recovered, _) = self.finish_pending_merge(&mut journal).await?;
        self.send_batch(
            &mut journal,
            &binding.workspace,
            remote.backend.as_ref(),
            None,
        )
        .await?;
        let key = DatasetKey {
            table: dataset,
            identity: key,
        };
        let record = journal
            .conflicts()?
            .remove(&key)
            .ok_or_else(conflict_changed)?;
        let local = self.collect_rows().await?;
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
                let mutation = mutation(current, record.revision);
                journal.enqueue(&[mutation])?;
                self.send_batch(
                    &mut journal,
                    &binding.workspace,
                    remote.backend.as_ref(),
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

fn summarize(table: &str, value: &str) -> String {
    if table == "configs" {
        return "一项应用偏好".into();
    }
    let mut text = value.chars().take(600).collect::<String>();
    if text.len() < value.len() {
        text.push('…');
    }
    text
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

fn changes(
    local: &LocalRows,
    baseline: &HashMap<DatasetKey, Baseline>,
    conflicts: &BTreeMap<DatasetKey, DatasetRecord>,
    profile_id: &str,
    allow_profile_history: bool,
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
        (base.hash.is_some() && !local.contains_key(key) && !conflicts.contains_key(key))
            .then_some((key, None, base.revision))
    });
    let mut mutations: Vec<_> = upserts
        .chain(removals)
        .filter(|(key, _, _)| allow_profile_history || !key.table.ends_with(PROFILE_HISTORY_SUFFIX))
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
        local: Option<&mut LocalRows>,
    ) -> Result<u32> {
        let batch = journal.outbox()?;
        if batch.is_empty() {
            return Ok(0);
        }
        let results = remote.push(workspace, &batch).await?;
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

fn valid_coalescence(mutation: &DatasetMutation, record: &DatasetRecord) -> bool {
    if mutation.base_revision != 0
        || mutation.source_id.is_none()
        || record.revision <= 0
        || mutation.row.key.table != record.row.key.table
    {
        return false;
    }
    let Some(source) = observation(&mutation.row) else {
        return false;
    };
    // An established alias can return the canonical deletion on a later upload.
    record.row.row.is_none()
        || observation(&record.row).is_some_and(|canonical| {
            canonical.signature == source.signature
                && canonical.subject == source.subject
                && canonical.observed_at_ns.abs_diff(source.observed_at_ns)
                    <= source.window_ns as u64
        })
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
