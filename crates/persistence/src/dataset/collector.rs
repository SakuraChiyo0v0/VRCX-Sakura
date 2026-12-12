//! Collector-only transactional outbox. The SQLite writer that records an event
//! also stores a snapshot; a later cleanup or duration update cannot lose it.
use super::{
    codec::{adapt_local_record, CanonicalRow, ReferenceMap},
    policy::{classify, invalid, quote, TableClass},
    schema,
};
use crate::{DatabaseService, Error, Result};
use vrcx_0_sync_protocol::dataset::{
    collection::{history_tables, prefix},
    DatasetRow,
};

/// Open the narrow local journal first. Only a matching
/// profile installs triggers on the account's business tables.
pub fn ensure_journal(db: &DatabaseService) -> Result<()> {
    db.write_transaction(|tx| {
        let conn = tx.sqlite();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS dataset_sync_collect_state(
            id INTEGER PRIMARY KEY CHECK(id=1), account TEXT NOT NULL, device TEXT NOT NULL,
            workspace TEXT, generation INTEGER NOT NULL DEFAULT 0, active INTEGER NOT NULL DEFAULT 0,
            cursor INTEGER NOT NULL DEFAULT 0, last_upload TEXT
        );
        CREATE TABLE IF NOT EXISTS dataset_sync_collect_queue(
            seq INTEGER PRIMARY KEY AUTOINCREMENT, generation INTEGER NOT NULL, op TEXT NOT NULL UNIQUE,
            table_name TEXT NOT NULL, payload TEXT NOT NULL, base INTEGER, profile INTEGER NOT NULL
        );
        CREATE TABLE IF NOT EXISTS dataset_sync_collect_seen(
            table_name TEXT NOT NULL, identity TEXT NOT NULL, revision INTEGER NOT NULL,
            retired INTEGER NOT NULL, PRIMARY KEY(table_name,identity)
        ) WITHOUT ROWID;
        CREATE INDEX IF NOT EXISTS dataset_sync_collect_revision
            ON dataset_sync_collect_seen(revision);",
        ).map_err(Error::sqlite)
    })
}

pub fn install(db: &DatabaseService, owner: &str) -> Result<()> {
    let tables = history_tables(owner).ok_or_else(|| invalid("无效的采集账号"))?;
    let expected = crate::realtime::normalize_user_table_prefix(owner)?;
    if prefix(owner).as_deref() != Some(&expected) {
        return Err(invalid("采集账号不匹配"));
    }
    crate::realtime::ensure_realtime_tables(db, &expected)?;
    for table in &tables {
        let TableClass::Business(policy, account) = classify(table) else {
            return Err(invalid("采集表范围无效"));
        };
        schema::ensure_target_schema(db, table, policy, account)?;
    }
    db.write_transaction(|tx| {
        for table in &tables {
            install_capture(tx.sqlite(), table)?;
        }
        Ok(())
    })
}

fn install_capture(conn: &rusqlite::Connection, table: &str) -> Result<()> {
    let mut columns = schema::columns(conn, table)?;
    columns.sort();
    let json = columns
        .iter()
        .filter(|c| c.as_str() != "id")
        .map(|name| {
            let column = quote(name)?;
            Ok(format!("'{name}',NEW.{column}"))
        })
        .collect::<Result<Vec<_>>>()?
        .join(",");
    let profile = table.ends_with("_profile_field_history");
    let filter = if table.ends_with("_friend_log_history") {
        "AND NEW.type IN ('Friend','Unfriend','DisplayName','TrustLevel')"
    } else if profile {
        "AND NEW.field IN ('pronouns','profilePicture','background','bioLinks','languages','allowAvatarCopying')"
    } else {
        ""
    };
    let quoted = quote(table)?;
    for event in ["INSERT", "UPDATE"] {
        // Table names and column names were validated above. No user text in trigger SQL.
        let trigger = quote(&format!("dataset_sync_capture_{event}_{table}"))?;
        let ddl = format!(
            "DROP TRIGGER IF EXISTS {trigger};
             CREATE TRIGGER {trigger} AFTER {event} ON {quoted}
             WHEN EXISTS(SELECT 1 FROM dataset_sync_collect_state WHERE active=1 AND account<>NEW.user_id)
               AND NEW.user_id GLOB 'usr_?*' {filter}
             BEGIN
               INSERT INTO dataset_sync_collect_queue(generation,op,table_name,payload,profile)
               SELECT generation,lower(hex(randomblob(16))),'{table}',json_object({json}),{profile}
               FROM dataset_sync_collect_state WHERE id=1;
             END;"
        );
        conn.execute_batch(&ddl).map_err(Error::sqlite)?;
    }
    Ok(())
}

pub fn decode(table: &str, payload: &str) -> Result<DatasetRow> {
    let TableClass::Business(policy, _) = classify(table) else {
        return Err(invalid("无法识别采集记录"));
    };
    let mut row: CanonicalRow = serde_json::from_str(payload)?;
    adapt_local_record(table, policy, &mut row, &ReferenceMap::default())?;
    Ok(DatasetRow {
        key: row.key(table, policy)?,
        row: Some(serde_json::to_string(&row)?),
    })
}
