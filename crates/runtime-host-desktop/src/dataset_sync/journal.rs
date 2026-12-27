use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use vrcx_0_sync_protocol::dataset::{DatasetKey, DatasetMutation, DatasetRecord, DatasetRow};

use super::{DatasetError, DatasetUploads, Result};

use serde::{Deserialize, Serialize};

pub(super) struct Journal(pub(super) Connection);

#[derive(Deserialize, Serialize)]
pub(super) struct PendingMerge {
    pub operation_id: String,
    pub edits: Vec<MergeEdit>,
}

#[derive(Deserialize, Serialize)]
pub(super) struct MergeEdit {
    pub expected: DatasetRow,
    pub merged: DatasetRow,
    pub remote: DatasetRecord,
}

#[derive(Clone)]
pub(super) struct Binding {
    pub workspace: String,
    pub profile_id: String,
    pub connection: String,
    pub cursor: i64,
    pub paused: bool,
}

pub(super) struct Baseline {
    pub revision: i64,
    pub hash: Option<Vec<u8>>,
}

pub(super) type LocalRows = BTreeMap<DatasetKey, String>;

pub(super) fn hash(row: Option<&str>) -> Option<Vec<u8>> {
    row.map(|value| Sha256::digest(value.as_bytes()).to_vec())
}

impl Journal {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        db.execute_batch(
            "PRAGMA synchronous=FULL;
             CREATE TABLE IF NOT EXISTS binding (
                 id INTEGER PRIMARY KEY CHECK(id = 1),
                 workspace TEXT NOT NULL, profile_id TEXT NOT NULL,
                 connection TEXT NOT NULL, cursor INTEGER NOT NULL DEFAULT 0,
                 paused INTEGER NOT NULL DEFAULT 0, remaining INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS sync_progress (
                 id INTEGER PRIMARY KEY CHECK(id = 1),
                 last_success_at TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS profile_history_upload (
                 workspace TEXT PRIMARY KEY
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS upload_options (
                 workspace TEXT PRIMARY KEY, assistant INTEGER NOT NULL, memos INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS suspended_state (
                 workspace TEXT NOT NULL, profile_id TEXT NOT NULL, cursor INTEGER NOT NULL,
                 remaining INTEGER NOT NULL, last_success_at TEXT, pending_merge TEXT,
                 PRIMARY KEY (workspace,profile_id)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS suspended_baseline (
                 workspace TEXT NOT NULL, profile_id TEXT NOT NULL,
                 table_name TEXT NOT NULL, identity TEXT NOT NULL, revision INTEGER NOT NULL, hash BLOB,
                 PRIMARY KEY (workspace,profile_id,table_name,identity)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS suspended_outbox (
                 workspace TEXT NOT NULL, profile_id TEXT NOT NULL, id INTEGER NOT NULL, payload TEXT NOT NULL,
                 PRIMARY KEY (workspace,profile_id,id)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS archived_conflicts (
                 archive_id INTEGER PRIMARY KEY, workspace TEXT NOT NULL, profile_id TEXT NOT NULL,
                 saved_at TEXT NOT NULL, table_name TEXT NOT NULL, identity TEXT NOT NULL,
                 remote_revision INTEGER NOT NULL, remote_row TEXT, local_row TEXT, restored INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS baseline (
                 table_name TEXT NOT NULL, identity TEXT NOT NULL,
                 revision INTEGER NOT NULL, hash BLOB,
                 PRIMARY KEY(table_name, identity)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS conflicts (
                 table_name TEXT NOT NULL, identity TEXT NOT NULL,
                 remote_revision INTEGER NOT NULL, remote_row TEXT,
                 PRIMARY KEY(table_name, identity)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS outbox (
                 id INTEGER PRIMARY KEY, payload TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS collection_owners(
                 workspace TEXT, profile_id TEXT, owner TEXT, generation INTEGER NOT NULL DEFAULT 0,
                 status TEXT NOT NULL, PRIMARY KEY(workspace,profile_id,owner)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS collection_hold(
                 workspace TEXT, profile_id TEXT, owner TEXT, table_name TEXT, identity TEXT,
                 payload TEXT NOT NULL, PRIMARY KEY(workspace,profile_id,table_name,identity)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS screenshot_archive (
                 workspace TEXT, profile_id TEXT, owner TEXT, library TEXT NOT NULL, root TEXT NOT NULL,
                 source TEXT NOT NULL, since INTEGER NOT NULL, players INTEGER NOT NULL, room INTEGER NOT NULL,
                 failure TEXT, PRIMARY KEY(workspace,profile_id,owner)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS screenshot_read_mount (
                 workspace TEXT, profile_id TEXT, owner TEXT, library TEXT, root TEXT NOT NULL,
                 PRIMARY KEY(workspace,profile_id,owner,library)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS screenshot_receipts (
                 library TEXT, path TEXT, modified INTEGER NOT NULL, bytes INTEGER NOT NULL,
                 PRIMARY KEY(library,path)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS screenshot_hashes (
                 path TEXT PRIMARY KEY, modified INTEGER NOT NULL, bytes INTEGER NOT NULL, sha TEXT NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS pending_merge (
                 singleton INTEGER PRIMARY KEY CHECK(singleton = 1), payload TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS event_aliases (
                 workspace TEXT NOT NULL, profile_id TEXT NOT NULL,
                 table_name TEXT NOT NULL, source_identity TEXT NOT NULL,
                 canonical_identity TEXT NOT NULL, revision INTEGER NOT NULL,
                 source_row TEXT NOT NULL,
                 PRIMARY KEY (workspace,profile_id,table_name,source_identity)
             ) WITHOUT ROWID;",
        )?;
        Ok(Self(db))
    }

    pub fn binding(&self) -> Result<Option<Binding>> {
        Ok(self
            .0
            .query_row(
                "SELECT workspace, profile_id, connection, cursor, paused FROM binding WHERE id=1",
                [],
                |row| {
                    Ok(Binding {
                        workspace: row.get(0)?,
                        profile_id: row.get(1)?,
                        connection: row.get(2)?,
                        cursor: row.get(3)?,
                        paused: row.get(4)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn bind(
        &mut self,
        workspace: &str,
        profile_id: &str,
        encrypted: &str,
        uploads: DatasetUploads,
        drafts: &LocalRows,
    ) -> Result<()> {
        let current = self.binding()?;
        let tx = self.0.transaction()?;
        if current
            .as_ref()
            .is_some_and(|value| value.workspace == workspace && value.profile_id == profile_id)
        {
            tx.execute(
                "UPDATE binding SET connection=?1, paused=0 WHERE id=1",
                [encrypted],
            )?;
        } else {
            if current.is_some() {
                // Keep per-space state even if the server has disappeared. Never copy credentials.
                tx.execute_batch(
                    "INSERT INTO suspended_state
                       SELECT workspace, profile_id, cursor, remaining,
                              (SELECT last_success_at FROM sync_progress),
                              (SELECT payload FROM pending_merge) FROM binding;
                     INSERT INTO suspended_baseline SELECT workspace,profile_id,b.* FROM binding CROSS JOIN baseline b;
                     INSERT INTO suspended_outbox SELECT workspace,profile_id,o.* FROM binding CROSS JOIN outbox o;
                     INSERT INTO archived_conflicts(workspace,profile_id,saved_at,table_name,identity,remote_revision,remote_row)
                       SELECT workspace,profile_id,datetime('now'),c.* FROM binding CROSS JOIN conflicts c;")?;
                let mut save = tx.prepare(
                    "UPDATE archived_conflicts SET local_row=?1
                     WHERE (workspace,profile_id)=(SELECT workspace,profile_id FROM binding)
                       AND restored=0 AND table_name=?2 AND identity=?3",
                )?;
                for (key, value) in drafts {
                    save.execute(params![value, key.table, key.identity])?;
                }
                tx.execute_batch("DELETE FROM baseline; DELETE FROM outbox; DELETE FROM conflicts; DELETE FROM sync_progress; DELETE FROM pending_merge; DELETE FROM binding;")?;
            }
            tx.execute(
                "INSERT INTO binding(id,workspace,profile_id,connection) VALUES(1,?1,?2,?3)",
                params![workspace, profile_id, encrypted],
            )?;
            tx.execute_batch(
                "UPDATE binding SET (cursor, remaining) =
                    (SELECT cursor,remaining FROM suspended_state s WHERE s.workspace=binding.workspace AND s.profile_id=binding.profile_id)
                   WHERE EXISTS (SELECT 1 FROM suspended_state s WHERE s.workspace=binding.workspace AND s.profile_id=binding.profile_id);
                 INSERT INTO baseline SELECT table_name,identity,revision,hash FROM suspended_baseline JOIN binding USING(workspace,profile_id);
                 INSERT INTO outbox SELECT o.id,o.payload FROM suspended_outbox o JOIN binding USING(workspace,profile_id);
                 INSERT INTO conflicts SELECT table_name,identity,remote_revision,remote_row FROM archived_conflicts JOIN binding USING(workspace,profile_id) WHERE restored=0;
                 INSERT INTO pending_merge SELECT 1,pending_merge FROM suspended_state JOIN binding USING(workspace,profile_id) WHERE pending_merge IS NOT NULL;
                 INSERT INTO sync_progress SELECT 1,last_success_at FROM suspended_state JOIN binding USING(workspace,profile_id) WHERE last_success_at IS NOT NULL;
                 DELETE FROM suspended_state WHERE (workspace,profile_id)=(SELECT workspace,profile_id FROM binding);
                 DELETE FROM suspended_baseline WHERE (workspace,profile_id)=(SELECT workspace,profile_id FROM binding);
                 DELETE FROM suspended_outbox WHERE (workspace,profile_id)=(SELECT workspace,profile_id FROM binding);
                 UPDATE archived_conflicts SET restored=1 WHERE (workspace,profile_id)=(SELECT workspace,profile_id FROM binding);")?;
        }
        save_uploads(&tx, workspace, uploads)?;
        tx.commit()?;
        Ok(())
    }

    pub fn uploads(&self, workspace: &str) -> Result<DatasetUploads> {
        Ok(self.0.query_row(
            "SELECT coalesce((SELECT assistant FROM upload_options WHERE workspace=?1),0),
                    coalesce((SELECT memos FROM upload_options WHERE workspace=?1),1),
                    EXISTS (SELECT 1 FROM profile_history_upload WHERE workspace=?1)",
            [workspace],
            |row| {
                Ok(DatasetUploads {
                    assistant: row.get(0)?,
                    memos: row.get(1)?,
                    profile_history: row.get(2)?,
                })
            },
        )?)
    }

    pub fn set_uploads(&mut self, workspace: &str, uploads: DatasetUploads) -> Result<()> {
        let tx = self.0.transaction()?;
        save_uploads(&tx, workspace, uploads)?;
        tx.commit()?;
        Ok(())
    }

    pub fn pause(&self, paused: bool) -> Result<()> {
        self.0
            .execute("UPDATE binding SET paused=?1 WHERE id=1", [paused])?;
        Ok(())
    }

    pub fn disconnect(&self) -> Result<()> {
        self.0
            .execute("UPDATE binding SET connection='', paused=1 WHERE id=1", [])?;
        Ok(())
    }

    // A fresh visit after a local clear must not overwrite the cloud counter
    // using the revision from the previous visit history.
    pub fn forget_local_history(&mut self, keys: &[&DatasetKey]) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let tx = self.0.transaction()?;
        {
            let mut remove =
                tx.prepare_cached("DELETE FROM baseline WHERE table_name=?1 AND identity=?2")?;
            for key in keys {
                remove.execute(params![key.table, key.identity])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn baselines(&self) -> Result<HashMap<DatasetKey, Baseline>> {
        let mut query = self
            .0
            .prepare_cached("SELECT table_name,identity,revision,hash FROM baseline")?;
        let rows = query.query_map([], |row| {
            Ok((
                DatasetKey {
                    table: row.get(0)?,
                    identity: row.get(1)?,
                },
                Baseline {
                    revision: row.get(2)?,
                    hash: row.get(3)?,
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn event_state<'a>(
        &self,
        keys: impl IntoIterator<Item = &'a DatasetKey>,
    ) -> Result<(HashMap<DatasetKey, Baseline>, BTreeSet<DatasetKey>)> {
        let mut lookup = self.0.prepare_cached(
            "SELECT base.revision, base.hash, conflict.remote_revision
             FROM (SELECT ?1 AS table_name, ?2 AS identity) AS key
             LEFT JOIN baseline AS base USING (table_name,identity)
             LEFT JOIN conflicts AS conflict USING (table_name,identity)",
        )?;
        let mut baseline = HashMap::new();
        let mut unresolved = BTreeSet::new();
        for key in keys.into_iter().collect::<BTreeSet<_>>() {
            let (revision, hash, conflict): (Option<i64>, Option<Vec<u8>>, Option<i64>) = lookup
                .query_row(params![key.table, key.identity], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
                })?;
            if let Some(revision) = revision {
                baseline.insert(key.clone(), Baseline { revision, hash });
            }
            if conflict.is_some() {
                unresolved.insert(key.clone());
            }
        }
        Ok((baseline, unresolved))
    }

    pub fn conflicts(&self) -> Result<BTreeMap<DatasetKey, DatasetRecord>> {
        self.conflict_page(0, u32::MAX)
    }

    pub fn conflict_page(
        &self,
        offset: u32,
        limit: u32,
    ) -> Result<BTreeMap<DatasetKey, DatasetRecord>> {
        let mut query = self.0.prepare_cached(
            "SELECT table_name,identity,remote_revision,remote_row FROM conflicts ORDER BY table_name,identity LIMIT ?1 OFFSET ?2",
        )?;
        let rows = query.query_map([limit, offset], |row| {
            let key = DatasetKey {
                table: row.get(0)?,
                identity: row.get(1)?,
            };
            Ok((
                key.clone(),
                DatasetRecord {
                    revision: row.get(2)?,
                    row: DatasetRow {
                        key,
                        row: row.get(3)?,
                    },
                },
            ))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn pending_merge(&self) -> Result<Option<PendingMerge>> {
        let payload: Option<String> = self
            .0
            .query_row(
                "SELECT payload FROM pending_merge WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        payload
            .map(|payload| serde_json::from_str(&payload).map_err(|_| DatasetError::Journal))
            .transpose()
    }

    pub fn enqueue_merge(&self, merge: &PendingMerge) -> Result<()> {
        self.0.execute(
            "INSERT INTO pending_merge(singleton,payload) VALUES (1,?1)",
            [serde_json::to_string(merge).map_err(|_| DatasetError::Journal)?],
        )?;
        Ok(())
    }

    pub fn complete_merge(&mut self, adopted: &[DatasetRecord]) -> Result<()> {
        let tx = self.0.transaction()?;
        store_records(&tx, adopted)?;
        tx.execute("DELETE FROM pending_merge WHERE singleton = 1", [])?;
        tx.commit()?;
        Ok(())
    }

    pub fn counts(&self) -> Result<(u32, u32)> {
        Ok(self.0.query_row(
            "SELECT (SELECT count(*) FROM outbox) + coalesce((SELECT remaining FROM binding WHERE id=1),0), (SELECT count(*) FROM conflicts)", [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    pub fn completed_status(&self) -> Result<(u32, Option<String>)> {
        Ok(self.0.query_row(
            "SELECT (SELECT count(*) FROM baseline WHERE hash IS NOT NULL),
                    (SELECT last_success_at FROM sync_progress WHERE id=1)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?)
    }

    pub fn complete_cycle(&mut self, remaining: usize) -> Result<()> {
        let tx = self.0.transaction()?;
        tx.execute(
            "UPDATE binding SET remaining=?1 WHERE id=1",
            [remaining as i64],
        )?;
        tx.execute(
            "INSERT INTO sync_progress(id,last_success_at) VALUES(1,?1)
             ON CONFLICT(id) DO UPDATE SET last_success_at=excluded.last_success_at",
            [chrono::Utc::now().to_rfc3339()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn outbox(&self) -> Result<Vec<DatasetMutation>> {
        let mut query = self
            .0
            .prepare_cached("SELECT payload FROM outbox ORDER BY id")?;
        let rows = query.query_map([], |row| row.get::<_, String>(0))?;
        rows.map(|row| {
            let payload = row?;
            serde_json::from_str(&payload).map_err(|_| DatasetError::Journal)
        })
        .collect()
    }

    pub fn enqueue(&mut self, batch: &[DatasetMutation]) -> Result<()> {
        let tx = self.0.transaction()?;
        {
            let mut command = tx.prepare_cached("INSERT INTO outbox(payload) VALUES(?1)")?;
            for mutation in batch {
                command.execute([
                    serde_json::to_string(mutation).map_err(|_| DatasetError::Journal)?
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn acknowledge(
        &mut self,
        successes: &[DatasetRecord],
        conflicts: &[DatasetRecord],
        aliases: &[(DatasetRow, DatasetRecord)],
    ) -> Result<()> {
        let tx = self.0.transaction()?;
        store_records(&tx, successes)?;
        store_conflicts(&tx, conflicts)?;
        {
            let mut save_alias = tx.prepare_cached(
                "INSERT INTO event_aliases(workspace,profile_id,table_name,source_identity,
                                          canonical_identity,revision,source_row)
                 SELECT workspace,profile_id,?1,?2,?3,?4,?5 FROM binding WHERE id=1
                 ON CONFLICT(workspace,profile_id,table_name,source_identity) DO UPDATE SET
                    canonical_identity=excluded.canonical_identity,revision=excluded.revision,
                    source_row=excluded.source_row
                 WHERE excluded.revision >= event_aliases.revision",
            )?;
            for (source, canonical) in aliases {
                save_alias.execute(params![
                    source.key.table,
                    source.key.identity,
                    canonical.row.key.identity,
                    canonical.revision,
                    source.row,
                ])?;
            }
        }
        tx.execute("DELETE FROM outbox", [])?;
        tx.commit()?;
        Ok(())
    }

    pub fn pulled(
        &mut self,
        cursor: i64,
        successes: &[DatasetRecord],
        conflicts: &[DatasetRecord],
    ) -> Result<()> {
        let tx = self.0.transaction()?;
        store_records(&tx, successes)?;
        store_conflicts(&tx, conflicts)?;
        tx.execute("UPDATE binding SET cursor=?1 WHERE id=1", [cursor])?;
        tx.commit()?;
        Ok(())
    }

    pub fn resolve(&mut self, record: &DatasetRecord) -> Result<()> {
        let tx = self.0.transaction()?;
        store_records(&tx, std::slice::from_ref(record))?;
        tx.commit()?;
        Ok(())
    }
}

fn save_uploads(tx: &Transaction<'_>, workspace: &str, uploads: DatasetUploads) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO upload_options(workspace,assistant,memos) VALUES (?1,?2,?3)",
        params![workspace, uploads.assistant, uploads.memos],
    )?;
    if uploads.profile_history {
        tx.execute(
            "INSERT OR IGNORE INTO profile_history_upload (workspace) VALUES (?1)",
            [workspace],
        )?;
    } else {
        tx.execute(
            "DELETE FROM profile_history_upload WHERE workspace=?1",
            [workspace],
        )?;
    }
    // Discard old upload intents, never the local data or baseline. A later opt-in recomputes
    // changes from the current profile rather than replaying a stale draft.
    let mut query = tx.prepare("SELECT id,payload FROM outbox")?;
    let entries = query.query_map([], |row| {
        Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut removed = Vec::new();
    for entry in entries {
        let (id, payload) = entry?;
        let mutation: DatasetMutation =
            serde_json::from_str(&payload).map_err(|_| DatasetError::Journal)?;
        if !uploads.allows(&mutation.row.key.table) {
            removed.push(id);
        }
    }
    for id in removed {
        tx.execute("DELETE FROM outbox WHERE id=?1", [id])?;
    }
    Ok(())
}

fn store_records(tx: &Transaction<'_>, records: &[DatasetRecord]) -> Result<()> {
    let mut store = tx.prepare_cached(
        "INSERT INTO baseline(table_name,identity,revision,hash) VALUES(?1,?2,?3,?4)
         ON CONFLICT(table_name,identity) DO UPDATE SET revision=excluded.revision,hash=excluded.hash
         WHERE excluded.revision >= baseline.revision",
    )?;
    let mut clear = tx.prepare_cached(
        "DELETE FROM conflicts WHERE table_name=?1 AND identity=?2 AND remote_revision<=?3",
    )?;
    for value in records {
        let key = &value.row.key;
        store.execute(params![
            key.table,
            key.identity,
            value.revision,
            hash(value.row.row.as_deref())
        ])?;
        clear.execute(params![key.table, key.identity, value.revision])?;
    }
    Ok(())
}

fn store_conflicts(tx: &Transaction<'_>, records: &[DatasetRecord]) -> Result<()> {
    let mut store = tx.prepare_cached(
        "INSERT INTO conflicts(table_name,identity,remote_revision,remote_row) VALUES(?1,?2,?3,?4)
         ON CONFLICT(table_name,identity) DO UPDATE SET
            remote_revision=excluded.remote_revision, remote_row=excluded.remote_row",
    )?;
    for value in records {
        let key = &value.row.key;
        store.execute(params![
            key.table,
            key.identity,
            value.revision,
            value.row.row
        ])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synced_count_and_success_time_follow_the_workspace() {
        let mut journal = Journal::open(Path::new(":memory:")).unwrap();
        journal
            .bind(
                "first",
                "profile",
                "sealed",
                DatasetUploads::default(),
                &LocalRows::new(),
            )
            .unwrap();
        assert_eq!(journal.completed_status().unwrap(), (0, None));
        journal
            .0
            .execute_batch(
                "INSERT INTO baseline(table_name, identity, revision, hash)
             VALUES ('memos', 'live', 1, x'01'), ('memos', 'deleted', 2, NULL);",
            )
            .unwrap();
        journal.complete_cycle(0).unwrap();
        let (count, timestamp) = journal.completed_status().unwrap();
        assert_eq!(count, 1);
        assert!(chrono::DateTime::parse_from_rfc3339(timestamp.as_deref().unwrap()).is_ok());
        journal
            .bind(
                "first",
                "profile",
                "new sealed parameters",
                DatasetUploads::default(),
                &LocalRows::new(),
            )
            .unwrap();
        assert_eq!(journal.completed_status().unwrap(), (1, timestamp));
        journal
            .bind(
                "second",
                "profile",
                "sealed",
                DatasetUploads::default(),
                &LocalRows::new(),
            )
            .unwrap();
        assert_eq!(journal.completed_status().unwrap(), (0, None));
    }

    #[test]
    fn switching_without_the_old_server_preserves_drafts_queue_and_cursor() {
        let mut journal = Journal::open(Path::new(":memory:")).unwrap();
        let options = DatasetUploads::ALL;
        journal
            .bind("source", "device", "sealed", options, &LocalRows::new())
            .unwrap();
        let row = DatasetRow {
            key: DatasetKey {
                table: "memos".into(),
                identity: "key-a".into(),
            },
            row: Some("remote draft".into()),
        };
        let current = DatasetRecord {
            revision: 4,
            row: row.clone(),
        };
        let mut local = LocalRows::new();
        local.insert(row.key.clone(), "local draft".into());
        journal
            .pulled(4, &[], std::slice::from_ref(&current))
            .unwrap();
        let request = DatasetMutation {
            operation_id: "pending".into(),
            source_id: None,
            base_revision: 0,
            row: DatasetRow {
                key: DatasetKey {
                    table: "assistant_message".into(),
                    identity: "key-b".into(),
                },
                row: Some("next draft".into()),
            },
        };
        journal.enqueue(std::slice::from_ref(&request)).unwrap();
        journal.disconnect().unwrap();
        journal
            .bind("target", "device", "new", DatasetUploads::default(), &local)
            .unwrap();
        assert_eq!(journal.counts().unwrap(), (0, 0));
        assert_eq!(journal.binding().unwrap().unwrap().cursor, 0);
        assert_eq!(
            journal
                .0
                .query_row(
                    "SELECT local_row,remote_row FROM archived_conflicts",
                    [],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                )
                .unwrap(),
            ("local draft".into(), "remote draft".into())
        );
        assert_eq!(journal.uploads("source").unwrap(), options);
        journal
            .bind(
                "source",
                "device",
                "reconnected",
                options,
                &LocalRows::new(),
            )
            .unwrap();
        assert_eq!(journal.binding().unwrap().unwrap().cursor, 4);
        assert_eq!(journal.outbox().unwrap(), [request]);
        assert_eq!(journal.conflicts().unwrap()[&row.key], current);
        journal
            .set_uploads("source", DatasetUploads::default())
            .unwrap();
        assert!(journal.outbox().unwrap().is_empty());
        assert_eq!(journal.counts().unwrap(), (0, 1));
        assert!(!journal.uploads("source").unwrap().profile_history);
    }
}
