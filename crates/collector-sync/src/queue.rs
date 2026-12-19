use super::{CollectorError, CollectorReport, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::BTreeSet;
use vrcx_0_persistence::{dataset::collector, DatabaseService};
use vrcx_0_sync_protocol::dataset::{
    collection::permits_upload, event::valid_coalescence, DatasetMutation, DatasetPushResult,
};

pub(crate) struct Queue {
    pub conn: Connection,
    pub owner: String,
    pub device: String,
    pub workspace: Option<String>,
    pub generation: i64,
    pub cursor: i64,
    pub active: bool,
    pub profiles: bool,
}

impl Queue {
    pub fn open(db: &DatabaseService, owner: &str, device: String, profiles: bool) -> Result<Self> {
        let conn = Connection::open(db.db_path())?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute(
            "INSERT OR IGNORE INTO dataset_sync_collect_state(id,account,device) VALUES(1,?1,?2)",
            params![owner, device],
        )?;
        let (account, stored, workspace, generation, cursor, active) = conn.query_row(
            "SELECT account,device,workspace,generation,cursor,active
             FROM dataset_sync_collect_state WHERE id=1",
            [],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )?;
        if owner != account || device != stored {
            return Err(CollectorError::Identity);
        }
        Ok(Self {
            conn,
            owner: account,
            device,
            workspace,
            generation,
            cursor,
            active,
            profiles,
        })
    }

    pub fn report(&self) -> Result<CollectorReport> {
        let (pending, profile_pending) = self.conn.query_row(
            "SELECT count(*) FILTER (WHERE profile=0 OR (?1 AND generation=?2)),
                    count(*) FILTER (WHERE profile=1 AND (NOT ?1 OR generation<>?2))
             FROM dataset_sync_collect_queue",
            params![self.profiles, self.generation],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let last_upload_at = self.conn.query_row(
            "SELECT last_upload FROM dataset_sync_collect_state WHERE id=1",
            [],
            |r| r.get(0),
        )?;
        Ok(CollectorReport {
            active: self.active,
            pending,
            last_upload_at,
            profile_pending,
        })
    }

    // The delivery receipt may be newer than the last page of deletions.
    // Do not skip unrelated changes between that page and the receipt.
    pub fn confirmed_revision(&self) -> Result<i64> {
        let receipt: i64 = self.conn.query_row(
            "SELECT coalesce(max(revision),0) FROM dataset_sync_collect_seen",
            [],
            |r| r.get(0),
        )?;
        Ok(self.cursor.max(receipt))
    }

    pub fn bind(&mut self, workspace: &str) -> Result<()> {
        if self.workspace.as_deref().is_some_and(|w| w != workspace) {
            return Err(CollectorError::Identity);
        }
        if self.workspace.is_none() {
            self.conn.execute(
                "UPDATE dataset_sync_collect_state SET workspace=?1 WHERE id=1",
                [workspace],
            )?;
            self.workspace = Some(workspace.to_owned());
        }
        Ok(())
    }

    pub fn set_role(&mut self, active: bool, generation: i64) -> Result<()> {
        if self.active == active
            && self.generation == generation
            && !(active && self.profiles && self.report()?.profile_pending > 0)
        {
            return Ok(());
        }
        if generation < self.generation {
            return Err(CollectorError::Identity);
        }
        let tx = self.conn.transaction()?;
        // Reactivating extended history after explicit consent must never relabel
        // an unconfirmed operation from an earlier assignment.
        if generation != self.generation {
            let pending: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM dataset_sync_collect_queue
                WHERE profile=0 OR (profile=1 AND base IS NOT NULL))",
                [],
                |r| r.get(0),
            )?;
            if pending {
                return Err(CollectorError::Conflict);
            }
        }
        if active && self.profiles {
            // Only explicitly approved, never-submitted snapshots are eligible.
            // While unassigned, they must not block the next handoff.
            tx.execute("UPDATE dataset_sync_collect_queue SET generation=?1 WHERE profile=1 AND base IS NULL AND generation<>?1",[generation])?;
        }
        tx.execute(
            "UPDATE dataset_sync_collect_state SET active=?1,generation=?2 WHERE id=1",
            params![active, generation],
        )?;
        tx.commit()?;
        self.active = active;
        self.generation = generation;
        Ok(())
    }

    /// A collector can initialize in a different API order. Adopt only a
    /// complete one-to-one desktop roster. A partial sync must not renumber
    /// a different friendship or recycle a missing friend's number.
    pub fn align_friend_numbers(&mut self, numbers: &[(String, i64)]) -> Result<bool> {
        let mut seen = BTreeSet::new();
        let mut ids = BTreeSet::new();
        if !self.active
            || numbers.is_empty()
            || numbers.iter().any(|(id, n)| {
                !id.starts_with("usr_")
                    || *n <= 0
                    || *n > (1_i64 << 53) - 1
                    || !seen.insert(*n)
                    || !ids.insert(id.as_str())
            })
        {
            return Ok(true);
        }
        let prefix = vrcx_0_sync_protocol::dataset::collection::prefix(&self.owner)
            .ok_or(CollectorError::Identity)?;
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let local = {
            let mut read =
                tx.prepare(&format!("SELECT user_id FROM {prefix}_friend_log_current"))?;
            let rows = read.query_map([], |row| row.get::<_, String>(0))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        if local.len() != ids.len() || local.iter().any(|id| !ids.contains(id.as_str())) {
            return Ok(false);
        }
        {
            let mut update = tx.prepare(&format!(
                "UPDATE {prefix}_friend_log_current
                SET friend_number=?1 WHERE user_id=?2 AND friend_number IS NOT ?1"
            ))?;
            for (id, number) in numbers {
                update.execute(params![number, id])?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn retired(&mut self, through: i64, rows: Vec<(i64, String, String)>) -> Result<()> {
        let cursor = if rows.len() == 256 {
            rows[255].0
        } else {
            through
        };
        let tx = self.conn.transaction()?;
        for (revision, table, identity) in rows {
            tx.execute(
                "INSERT INTO dataset_sync_collect_seen VALUES(?1,?2,?3,1)
                ON CONFLICT(table_name,identity) DO UPDATE SET revision=excluded.revision,retired=1
                WHERE revision<excluded.revision",
                params![table, identity, revision],
            )?;
        }
        tx.execute(
            "UPDATE dataset_sync_collect_state SET cursor=?1 WHERE id=1",
            [cursor],
        )?;
        tx.commit()?;
        self.cursor = cursor;
        Ok(())
    }

    pub fn suspended(&self) -> Result<Vec<(String, String, String)>> {
        let mut q = self.conn.prepare(
            "SELECT op,table_name,payload FROM dataset_sync_collect_queue
            WHERE profile=1 AND base IS NOT NULL",
        )?;
        let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn batch(&mut self) -> Result<Vec<DatasetMutation>> {
        let tx = self.conn.transaction()?;
        let raw = {
            let mut query = tx.prepare(
                "SELECT op,table_name,payload,base FROM dataset_sync_collect_queue
                WHERE generation=?1 AND (?2 OR profile=0) ORDER BY seq LIMIT 128",
            )?;
            let rows = query.query_map(params![self.generation, self.profiles], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                ))
            })?;
            rows.collect::<rusqlite::Result<Vec<_>>>()?
        };
        let mut batch = Vec::new();
        let mut keys = BTreeSet::new();
        for (op, table, payload, base) in raw {
            let row = collector::decode(&table, &payload)?;
            if !permits_upload(&self.owner, &row, self.profiles) {
                return Err(CollectorError::Identity);
            }
            if !keys.insert(row.key.clone()) {
                continue;
            }
            let known: Option<(i64, bool)> = tx
                .query_row(
                    "SELECT revision,retired FROM dataset_sync_collect_seen
                 WHERE table_name=?1 AND identity=?2",
                    params![table, row.key.identity],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if known.is_some_and(|(_, retired)| retired) {
                tx.execute("DELETE FROM dataset_sync_collect_queue WHERE op=?1", [op])?;
                continue;
            }
            let rev = base.or_else(|| known.map(|x| x.0)).unwrap_or_default();
            if base.is_none() {
                tx.execute(
                    "UPDATE dataset_sync_collect_queue SET base=?1 WHERE op=?2",
                    params![rev, op],
                )?;
            }
            batch.push(DatasetMutation {
                operation_id: op,
                base_revision: rev,
                row,
                source_id: Some(self.device.clone()),
            });
        }
        tx.commit()?;
        Ok(batch)
    }

    pub fn acknowledge(
        &mut self,
        batch: &[DatasetMutation],
        receipts: Vec<DatasetPushResult>,
    ) -> Result<()> {
        if batch.len() != receipts.len() {
            return Err(CollectorError::Conflict);
        }
        let tx = self.conn.transaction()?;
        for (m, result) in batch.iter().zip(receipts) {
            let (revision, retired) = match result {
                DatasetPushResult::Applied(r) if r.row == m.row => (r.revision, false),
                DatasetPushResult::Conflict(Some(r)) if r.row == m.row => (r.revision, false),
                DatasetPushResult::Conflict(Some(r))
                    if r.row.key == m.row.key && r.row.row.is_none() =>
                {
                    (r.revision, true)
                }
                DatasetPushResult::Coalesced(r) if valid_coalescence(m, &r) => (r.revision, true),
                _ => return Err(CollectorError::Conflict),
            };
            tx.execute("INSERT INTO dataset_sync_collect_seen VALUES(?1,?2,?3,?4)
              ON CONFLICT(table_name,identity) DO UPDATE SET revision=excluded.revision,retired=excluded.retired
              WHERE revision<=excluded.revision",params![m.row.key.table,m.row.key.identity,revision,retired])?;
            tx.execute(
                "DELETE FROM dataset_sync_collect_queue WHERE op=?1",
                [&m.operation_id],
            )?;
        }
        tx.execute(
            "UPDATE dataset_sync_collect_state SET last_upload=?1 WHERE id=1",
            [chrono::Utc::now().to_rfc3339()],
        )?;
        tx.commit()?;
        Ok(())
    }
}
