use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use vrcx_0_sync_protocol::dataset::{DatasetKey, DatasetRow};

use crate::{DatabaseService, Error, Result};

mod codec;
pub mod collector;
mod policy;
mod profile;
mod schema;
mod scope;
pub mod standby;

pub use scope::{lookup_conflicts, DatasetAccountPreview, DatasetUploads};

pub use policy::portable_config_key;
pub use profile::{ensure_profile_id, profile_id, renew_profile_id, sanitize_backup_snapshot};

use codec::{apply_row, read_matching_rows, read_rows, CanonicalRow, LocalRow, ReferenceMap};
use policy::{classify, invalid, TableClass, TablePolicy};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExcludedTable {
    pub table: String,
    pub reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatasetSnapshot {
    pub rows: Vec<DatasetRow>,
    pub excluded_tables: Vec<ExcludedTable>,
    pub unrecognized_tables: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApplyReport {
    Applied { changed: u32 },
    PreconditionFailed { key: DatasetKey },
    MissingDependency { key: DatasetKey },
}

struct PlannedChange<'a> {
    before: &'a DatasetRow,
    after: &'a DatasetRow,
    write: Option<CanonicalRow>,
    deleted: Option<CanonicalRow>,
    policy: TablePolicy,
    prefix: Option<&'a str>,
}

pub fn scan(db: &DatabaseService) -> Result<DatasetSnapshot> {
    if !db.is_main_mode() {
        return Err(invalid("数据库正在升级或恢复，暂缓扫描同步数据。"));
    }
    scan_path(db.db_path())
}

/// Read a consistent SQLite snapshot without creating or upgrading the source database.
pub fn scan_path(path: &Path) -> Result<DatasetSnapshot> {
    let connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(Error::sqlite)?;
    connection
        .busy_timeout(std::time::Duration::from_secs(5))
        .map_err(Error::sqlite)?;
    let tx = connection.unchecked_transaction().map_err(Error::sqlite)?;
    let references = ReferenceMap::read(&tx)?;
    let mut rows = Vec::new();
    let mut excluded_tables = Vec::new();
    let mut unrecognized_tables = Vec::new();
    for table in schema::installed_tables(&tx)? {
        match classify(&table) {
            TableClass::Business(policy, _) => {
                let found = read_rows(&tx, &table, policy, &references)?;
                for (key, row) in found {
                    rows.push(DatasetRow {
                        key,
                        row: Some(row.json),
                    });
                }
            }
            TableClass::LocalOnly(reason) => excluded_tables.push(ExcludedTable {
                table,
                reason: reason.to_owned(),
            }),
            TableClass::Unrecognized => unrecognized_tables.push(table),
        }
    }
    rows.sort_unstable_by(|left, right| left.key.cmp(&right.key));
    Ok(DatasetSnapshot {
        rows,
        excluded_tables,
        unrecognized_tables,
    })
}

/// Apply the batch in one SQLite transaction only if every row matches its expected local value.
pub fn apply(
    db: &DatabaseService,
    expected: &[DatasetRow],
    desired: &[DatasetRow],
) -> Result<ApplyReport> {
    apply_rows(db, expected, desired, None)
}

/// Apply a planned merge and record its operation in the same SQLite transaction.
pub fn apply_merge(
    db: &DatabaseService,
    operation: &str,
    expected: &[DatasetRow],
    desired: &[DatasetRow],
) -> Result<ApplyReport> {
    apply_rows(db, expected, desired, Some(operation))
}

fn apply_rows(
    db: &DatabaseService,
    expected: &[DatasetRow],
    desired: &[DatasetRow],
    merge_operation: Option<&str>,
) -> Result<ApplyReport> {
    if !db.is_main_mode() {
        return Err(invalid("数据库正在升级或恢复，暂缓应用同步数据。"));
    }
    if expected.len() != desired.len() {
        return Err(invalid("同步批次缺少对应的本地版本。"));
    }

    let mut seen = BTreeSet::new();
    let mut changes = Vec::with_capacity(desired.len());
    for (before, after) in expected.iter().zip(desired) {
        if before.key != after.key || !seen.insert(&after.key) {
            return Err(invalid("同步批次包含不匹配或重复的记录标识。"));
        }
        let TableClass::Business(policy, prefix) = classify(&after.key.table) else {
            return Err(invalid("本版本不支持该数据表的同步。"));
        };
        let parsed = after
            .row
            .as_deref()
            .map(CanonicalRow::from_json)
            .transpose()?;
        if let Some(row) = &parsed {
            row.validate(&after.key, policy)?;
        }
        let deleted = if parsed.is_none() {
            before
                .row
                .as_deref()
                .map(CanonicalRow::from_json)
                .transpose()?
        } else {
            None
        };
        if let Some(row) = &deleted {
            row.validate(&after.key, policy)?;
        }
        changes.push(PlannedChange {
            before,
            after,
            write: parsed,
            deleted,
            policy,
            prefix,
        });
    }

    for change in &changes {
        schema::ensure_target_schema(db, &change.after.key.table, change.policy, change.prefix)?;
    }

    let touched_configs = changes
        .iter()
        .any(|change| change.before.row != change.after.row && change.after.key.table == "configs");
    let outcome = db.write_transaction(|tx| {
        let connection = tx.sqlite();
        if let Some(operation) = merge_operation {
            connection
                .execute(
                    "CREATE TABLE IF NOT EXISTS dataset_sync_merge_receipt (
                        singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
                        operation_id TEXT NOT NULL,
                        changed INTEGER NOT NULL
                    )",
                    [],
                )
                .map_err(Error::sqlite)?;
            let prior = connection
                .query_row(
                    "SELECT changed FROM dataset_sync_merge_receipt WHERE singleton = 1 AND operation_id = ?1",
                    [operation],
                    |row| row.get::<_, u32>(0),
                )
                .optional()
                .map_err(Error::sqlite)?;
            if let Some(changed) = prior {
                return Ok(ApplyReport::Applied { changed });
            }
        }
        let mut references = ReferenceMap::read(connection)?;
        let mut current = BTreeMap::<DatasetKey, LocalRow>::new();
        let mut tables = BTreeMap::<&str, Vec<&PlannedChange>>::new();
        for change in &changes {
            tables
                .entry(change.after.key.table.as_str())
                .or_default()
                .push(change);
        }
        for (table, group) in tables {
            let (candidates, policy) = (
                group
                    .iter()
                    .filter_map(|change| change.write.as_ref().or(change.deleted.as_ref()))
                    .collect::<Vec<_>>(),
                group[0].policy,
            );
            // A row absent on both sides carries only its hash, so fall back to verifying the table.
            let matching = if candidates.len() == group.len() {
                read_matching_rows(connection, table, policy, &references, &candidates)?
            } else {
                read_rows(connection, table, policy, &references)?
            };
            current.extend(matching);
        }

        for change in &changes {
            let actual = current.get(&change.before.key).map(|row| row.json.as_str());
            if actual != change.before.row.as_deref() {
                return Ok(ApplyReport::PreconditionFailed {
                    key: change.before.key.clone(),
                });
            }
        }

        changes.sort_by_key(|change| dependency_rank(change.after));
        connection
            .execute_batch("SAVEPOINT dataset_sync_apply")
            .map_err(Error::sqlite)?;
        let mut changed = 0_u32;
        for change in &changes {
            if change.before.row == change.after.row {
                continue;
            }
            let Some(()) = apply_row(
                connection,
                &change.after.key.table,
                change.policy,
                current.get(&change.after.key),
                change.write.as_ref(),
                &mut references,
            )?
            else {
                connection
                    .execute_batch("ROLLBACK TO dataset_sync_apply; RELEASE dataset_sync_apply")
                    .map_err(Error::sqlite)?;
                return Ok(ApplyReport::MissingDependency {
                    key: change.after.key.clone(),
                });
            };
            changed = changed
                .checked_add(1)
                .ok_or_else(|| invalid("同步批次记录数溢出。"))?;
        }
        invalidate_location_caches(connection, &changes)?;
        connection
            .execute_batch("RELEASE dataset_sync_apply")
            .map_err(Error::sqlite)?;
        if let Some(operation) = merge_operation {
            connection
                .execute(
                    "INSERT INTO dataset_sync_merge_receipt(singleton,operation_id,changed) VALUES (1,?1,?2)
                     ON CONFLICT(singleton) DO UPDATE SET operation_id=excluded.operation_id, changed=excluded.changed",
                    rusqlite::params![operation, changed],
                )
                .map_err(Error::sqlite)?;
        }
        Ok(ApplyReport::Applied { changed })
    })?;
    if touched_configs && matches!(outcome, ApplyReport::Applied { .. }) {
        db.bump_config_generation();
    }
    Ok(outcome)
}

// Older visits and remote deletes fall outside incremental activity cursors.
// Invalidate the affected account in the same transaction. Owner 0 is shared.
fn invalidate_location_caches(
    connection: &Connection,
    changes: &[PlannedChange<'_>],
) -> Result<()> {
    let mut owners = BTreeSet::new();
    let mut shared = false;
    let mut social = BTreeSet::new();
    for change in changes {
        if change.before.row != change.after.row {
            if let Some(prefix) = change.prefix.filter(|_| {
                let name = &change.after.key.table;
                name.ends_with("_feed_online_offline")
                    || name.ends_with("_feed_gps")
                    || name.ends_with("_friend_log_history")
            }) {
                social.insert(prefix);
            }
        }
        if change.after.key.table != "gamelog_location" || change.before.row == change.after.row {
            continue;
        }
        if let Some(row) = change.write.as_ref().or(change.deleted.as_ref()) {
            if let Some(prefix) = row.owner_prefix()? {
                owners.insert(prefix);
            } else {
                shared = true;
            }
        }
    }
    if !shared && owners.is_empty() && social.is_empty() {
        return Ok(());
    }
    for table in schema::installed_tables(connection)? {
        if !matches!(classify(&table), TableClass::LocalOnly(_)) {
            continue;
        }
        for suffix in [
            "_activity_sync_state_v2",
            "_activity_bucket_cache_v2",
            "_activity_page_cache",
        ] {
            let Some(prefix) = table.strip_suffix(suffix) else {
                continue;
            };
            let own_visits = shared || owners.contains(prefix);
            let friends = social.contains(prefix);
            if own_visits || friends {
                let filter = match (suffix, own_visits, friends) {
                    ("_activity_sync_state_v2", true, false) => " WHERE is_self=1",
                    ("_activity_sync_state_v2", false, true) => " WHERE is_self=0",
                    _ => "",
                };
                connection
                    .execute(
                        &format!("DELETE FROM {}{filter}", policy::quote(&table)?),
                        [],
                    )
                    .map_err(Error::sqlite)?;
            }
        }
    }
    Ok(())
}

/// Preserve favorite parent existence in the change log, even when a device pulls one page at a time.
pub fn dependency_rank(row: &DatasetRow) -> u8 {
    match (row.key.table.as_str(), row.row.is_some()) {
        ("vrcx0_favorite_group", true) => 0,
        ("vrcx0_favorite_group", false) => 2,
        _ => 1,
    }
}

#[cfg(test)]
mod tests;
