//! Private desktop observations. Nothing is inserted in a history table until
//! the canonical PostgreSQL revision comes back through the ordinary pull.
use crate::common::DbParams;
use crate::database::DatabaseWriteTransaction;
use crate::{collection_mode, DatabaseService, Error, Result};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{Map, Value};
use vrcx_0_sync_protocol::dataset::{
    collection::{automatic_relationship, permits_upload, prefix, StandbyScope, FEEDS},
    DatasetMutation,
};

// Retain the last 90-second heartbeat lease plus one regular desktop poll.
// Pending recovery rows never expire, including while the application is closed.
const OVERLAP_SECONDS: i64 = 120;

#[derive(Default, Debug)]
pub struct StandbyReport {
    pub active: bool,
    pub buffered: u32,
    pub pending: u32,
    pub recovered: u32,
    pub isolated: u32,
}

pub(crate) fn ensure_schema(db: &DatabaseService) -> Result<()> {
    db.write_transaction(|tx| {
        tx.sqlite()
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS dataset_sync_standby_source (
                id INTEGER PRIMARY KEY, account_prefix TEXT NOT NULL, owner TEXT NOT NULL,
                workspace TEXT NOT NULL, profile_id TEXT NOT NULL, device TEXT NOT NULL,
                generation INTEGER NOT NULL, active INTEGER NOT NULL DEFAULT 1,
                heartbeat INTEGER NOT NULL, gap TEXT, interrupted INTEGER NOT NULL DEFAULT 0,
                recovered INTEGER NOT NULL DEFAULT 0,
                started_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
                UNIQUE(workspace,profile_id,owner,device,generation)
            );
            CREATE UNIQUE INDEX IF NOT EXISTS dataset_sync_standby_active
                ON dataset_sync_standby_source(account_prefix) WHERE active=1;
            CREATE TABLE IF NOT EXISTS dataset_sync_standby_queue (
                seq INTEGER PRIMARY KEY AUTOINCREMENT, source INTEGER NOT NULL,
                op TEXT NOT NULL UNIQUE, captured INTEGER NOT NULL, pending INTEGER NOT NULL,
                table_name TEXT NOT NULL, payload TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS dataset_sync_standby_batch
                ON dataset_sync_standby_queue(source,pending,seq);",
            )
            .map_err(Error::sqlite)
    })
}

fn source_id(conn: &Connection, scope: &StandbyScope) -> Result<Option<i64>> {
    conn.query_row(
        "SELECT id FROM dataset_sync_standby_source
         WHERE workspace=?1 AND profile_id=?2 AND owner=?3 AND device=?4 AND generation=?5",
        params![
            scope.workspace,
            scope.profile_id,
            scope.owner,
            scope.device,
            scope.generation
        ],
        |row| row.get(0),
    )
    .optional()
    .map_err(Error::sqlite)
}

/// Install the policy and its target together. This entry point is desktop-only:
/// a headless collector waiting for permission has no standby source.
pub fn activate(
    db: &DatabaseService,
    scope: &StandbyScope,
    heartbeat: i64,
    gap: Option<&str>,
) -> Result<()> {
    let account = prefix(&scope.owner).ok_or_else(|| super::invalid("无效的托管账号"))?;
    if scope.workspace.is_empty()
        || scope.device.is_empty()
        || scope.profile_id.is_empty()
        || scope.generation < 1
        || scope.device == scope.profile_id
        || super::profile_id(db)?.as_deref() != Some(&scope.profile_id)
    {
        return Err(super::invalid("请核对托管账号和本机资料库"));
    }
    collection_mode::ensure_table(db)?;
    db.write_transaction(|tx| {
        let conn = tx.sqlite();
        conn.execute(
            "INSERT INTO dataset_sync_collection_mode(account_prefix) VALUES(?1)
             ON CONFLICT(account_prefix) DO UPDATE SET resumed_at=NULL WHERE resumed_at IS NOT NULL",
            [&account],
        ).map_err(Error::sqlite)?;
        let id = source_id(conn, scope)?;
        conn.execute(
            "UPDATE dataset_sync_standby_source SET active=0
             WHERE account_prefix=?1 AND active=1 AND id IS NOT ?2",
            params![account, id],
        ).map_err(Error::sqlite)?;
        conn.execute(
            "INSERT INTO dataset_sync_standby_source
                (account_prefix,owner,workspace,profile_id,device,generation,heartbeat,gap)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(workspace,profile_id,owner,device,generation)
             DO UPDATE SET active=1 WHERE active=0",
            params![account, scope.owner, scope.workspace, scope.profile_id, scope.device,
                    scope.generation, heartbeat, gap],
        ).map_err(Error::sqlite)?;
        Ok(())
    })
}

/// Bind exactly the same fields as the ordinary INSERT, excluding local row ids.
/// Return zero business rows so the caller never projects a provisional event.
pub(crate) fn capture(
    tx: &DatabaseWriteTransaction<'_>,
    account: &str,
    suffix: &str,
    args: &DbParams,
) -> Result<i64> {
    capture_with_prefix(tx, account, suffix, args, "")
}

pub(crate) fn capture_roster_add(
    tx: &DatabaseWriteTransaction<'_>,
    account: &str,
    args: &DbParams,
) -> Result<i64> {
    capture_with_prefix(
        tx,
        account,
        "friend_log_history",
        args,
        vrcx_0_sync_protocol::dataset::event::ROSTER_ADD_PREFIX,
    )
}

fn capture_with_prefix(
    tx: &DatabaseWriteTransaction<'_>,
    account: &str,
    suffix: &str,
    args: &DbParams,
    op_prefix: &str,
) -> Result<i64> {
    let user = args
        .get("@user_id")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if !user.starts_with("usr_")
        || user.len() <= 4
        || !(FEEDS.contains(&suffix)
            || (suffix == "friend_log_history"
                && args
                    .get("@type")
                    .and_then(Value::as_str)
                    .is_some_and(automatic_relationship)))
    {
        return Ok(0);
    }
    let mut fields: Map<_, _> = args
        .iter()
        .map(|(key, value)| (key.trim_start_matches('@').to_owned(), value.clone()))
        .collect();
    if suffix == "feed_avatar" {
        fields.insert("current_avatar_thumbnail_image_url".into(), Value::Null);
        fields.insert(
            "previous_current_avatar_thumbnail_image_url".into(),
            Value::Null,
        );
    }
    let payload = serde_json::to_string(&fields)?;
    tx.sqlite()
        .execute(
            "INSERT INTO dataset_sync_standby_queue(source,op,captured,pending,table_name,payload)
         SELECT id,?5 || lower(hex(randomblob(16))),unixepoch(),0,?3,?4
         FROM dataset_sync_standby_source
         WHERE active=1 AND account_prefix=?1 AND owner<>?2",
            params![
                account,
                user,
                format!("{account}_{suffix}"),
                payload,
                op_prefix
            ],
        )
        .map_err(Error::sqlite)?;
    Ok(0)
}

/// Mark the uncertainty durably even if the desktop restarts before reconnection.
pub fn interrupt(
    db: &DatabaseService,
    workspace: &str,
    profile: &str,
    owner: Option<&str>,
) -> Result<()> {
    collection_mode::ensure_table(db)?;
    db.write_transaction(|tx| {
        tx.sqlite()
            .execute(
                "UPDATE dataset_sync_standby_source SET interrupted=1
             WHERE workspace=?1 AND profile_id=?2 AND active=1 AND interrupted<>1
               AND (?3 IS NULL OR owner=?3)",
                params![workspace, profile, owner],
            )
            .map_err(Error::sqlite)?;
        Ok(())
    })
}

/// Called only after a healthy, drained heartbeat. No status poll can move this
/// checkpoint. A heartbeat jump also covers a power cut during desktop restart.
pub fn checkpoint(
    db: &DatabaseService,
    scope: &StandbyScope,
    heartbeat: i64,
    gap: Option<&str>,
    released: bool,
    continuous_since: Option<i64>,
) -> Result<bool> {
    collection_mode::ensure_table(db)?;
    db.write_transaction(|tx| {
        let conn = tx.sqlite();
        let Some(id) = source_id(conn, scope)? else {
            return Ok(false);
        };
        let (previous, old_gap, interrupted): (i64, Option<String>, i64) = conn
            .query_row(
                "SELECT heartbeat,gap,interrupted FROM dataset_sync_standby_source WHERE id=?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(Error::sqlite)?;
        if heartbeat < previous {
            return Err(super::invalid("NAS 心跳时间已回退，请核对采集器状态"));
        }
        let gap_changed = gap.is_some() && gap != old_gap.as_deref();
        // PostgreSQL can restart before the collector. Its last good row
        // may still look online for 90 s. Require a new heartbeat after
        // reconnect (state 2), a new closed gap or a completed handoff.
        let wait = !released
            && !gap_changed
            && (interrupted == 1 || (interrupted == 2 && heartbeat == previous));
        // A sleeping desktop or a failed poll can miss many healthy NAS
        // heartbeats. Only promote provisional rows when the collector cannot
        // account for that interval. Never demote an upload awaiting its ACK.
        let covered = continuous_since.is_some_and(|start| start <= previous);
        if gap_changed || released || (!covered && (interrupted != 0 || heartbeat - previous > 90))
        {
            conn.execute(
                "UPDATE dataset_sync_standby_queue SET pending=1 WHERE source=?1 AND pending=0",
                [id],
            )
            .map_err(Error::sqlite)?;
        } else if !wait {
            conn.execute(
                "DELETE FROM dataset_sync_standby_queue WHERE source=?1 AND pending=0
                    AND captured < min(unixepoch(), ?2) - ?3",
                params![id, heartbeat, OVERLAP_SECONDS],
            )
            .map_err(Error::sqlite)?;
        }
        conn.execute(
            "UPDATE dataset_sync_standby_source SET heartbeat=?2,gap=?3,interrupted=?4 WHERE id=?1",
            params![id, heartbeat, gap, if wait { 2 } else { 0 }],
        )
        .map_err(Error::sqlite)?;
        Ok(!wait)
    })
}

pub fn batch(db: &DatabaseService, scope: &StandbyScope) -> Result<Vec<DatasetMutation>> {
    batch_after(db, scope, None)
}

/// Page without retiring the previous batch. A failed pull must leave the
/// original operation ids and every visible observation available for retry.
pub fn batch_after(
    db: &DatabaseService,
    scope: &StandbyScope,
    after: Option<&str>,
) -> Result<Vec<DatasetMutation>> {
    db.write_transaction(|tx| {
        let conn = tx.sqlite();
        let Some(id) = source_id(conn, scope)? else {
            return Ok(vec![]);
        };
        let mut query = conn
            .prepare(
                "SELECT op,table_name,payload FROM dataset_sync_standby_queue
             WHERE source=?1 AND pending=1 AND seq > CASE WHEN ?2 IS NULL THEN 0
                 ELSE (SELECT seq FROM dataset_sync_standby_queue WHERE source=?1 AND op=?2) END
             ORDER BY seq LIMIT 128",
            )
            .map_err(Error::sqlite)?;
        let mut rows = query.query(params![id, after]).map_err(Error::sqlite)?;
        let mut changes = Vec::new();
        let mut bytes = 0;
        while let Some(item) = rows.next().map_err(Error::sqlite)? {
            let table: String = item.get(1).map_err(Error::sqlite)?;
            let payload: String = item.get(2).map_err(Error::sqlite)?;
            let row = super::collector::decode(&table, &payload)?;
            if !permits_upload(&scope.owner, &row, false) {
                return Err(super::invalid("暂存记录不属于当前托管范围"));
            }
            bytes += payload.len() + row.key.identity.len();
            if bytes > 8 * 1024 * 1024 && !changes.is_empty() {
                break;
            }
            changes.push(DatasetMutation {
                operation_id: item.get(0).map_err(Error::sqlite)?,
                base_revision: 0,
                source_id: Some(scope.profile_id.clone()),
                row,
            });
        }
        Ok(changes)
    })
}

pub fn acknowledge(
    db: &DatabaseService,
    scope: &StandbyScope,
    receipts: &[(String, bool)],
) -> Result<()> {
    db.write_transaction(|tx| {
        let conn = tx.sqlite();
        let id = source_id(conn, scope)?.ok_or_else(|| super::invalid("托管绑定已变化"))?;
        let mut recovered = 0;
        for (op, added) in receipts {
            let removed = conn.execute(
                "DELETE FROM dataset_sync_standby_queue WHERE source=?1 AND pending=1 AND op=?2",
                params![id, op],
            ).map_err(Error::sqlite)?;
            if *added && removed == 1 {
                recovered += 1;
            }
        }
        conn.execute(
            "UPDATE dataset_sync_standby_source SET recovered=recovered+?2 WHERE id=?1",
            params![id, recovered],
        )
        .map_err(Error::sqlite)?;
        Ok(())
    })
}

pub fn report(db: &DatabaseService, scope: &StandbyScope) -> Result<StandbyReport> {
    collection_mode::ensure_table(db)?;
    db.write_transaction(|tx| {
        let conn = tx.sqlite();
        let id = source_id(conn, scope)?;
        let mut report = StandbyReport::default();
        if let Some(id) = id {
            (report.active, report.recovered, report.buffered, report.pending) = conn.query_row(
                "SELECT active,recovered,
                    (SELECT count(*) FROM dataset_sync_standby_queue WHERE source=?1),
                    (SELECT count(*) FROM dataset_sync_standby_queue WHERE source=?1 AND (pending=1 OR s.interrupted<>0))
                 FROM dataset_sync_standby_source s WHERE id=?1",
                [id], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
            ).map_err(Error::sqlite)?;
        }
        report.isolated = conn.query_row(
            "SELECT count(*) FROM dataset_sync_standby_queue q
             JOIN dataset_sync_standby_source s ON q.source=s.id
             WHERE s.workspace=?1 AND s.profile_id=?2 AND s.owner=?3 AND s.id IS NOT ?4",
            params![scope.workspace, scope.profile_id, scope.owner, id], |row| row.get(0),
        ).map_err(Error::sqlite)?;
        Ok(report)
    })
}
