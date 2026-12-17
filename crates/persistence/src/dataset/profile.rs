use std::path::Path;

use rusqlite::{Connection, OpenFlags, OptionalExtension};
use uuid::Uuid;

use crate::{DatabaseService, Error, Result};

use super::policy::{classify, invalid, portable_config_key, quote, TableClass};
use super::schema::{installed_tables, table_exists};

const PROFILE_TABLE: &str = "dataset_sync_local_meta";
const CREATE_PROFILE_TABLE: &str = "CREATE TABLE IF NOT EXISTS dataset_sync_local_meta (
    singleton INTEGER PRIMARY KEY CHECK(singleton = 1), profile_id TEXT NOT NULL
)";

pub fn profile_id(db: &DatabaseService) -> Result<Option<String>> {
    let exists = db.execute(
        "SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'dataset_sync_local_meta'",
        &Default::default(),
    )?;
    if exists.is_empty() {
        return Ok(None);
    }
    let rows = db.execute(
        "SELECT profile_id FROM dataset_sync_local_meta WHERE singleton = 1",
        &Default::default(),
    )?;
    rows.first()
        .map(|row| crate::common::strict_row_string(row, 0))
        .transpose()
}

pub fn ensure_profile_id(db: &DatabaseService) -> Result<String> {
    set_profile_id(db, false)
}

pub fn renew_profile_id(db: &DatabaseService) -> Result<String> {
    set_profile_id(db, true)
}

fn set_profile_id(db: &DatabaseService, renew: bool) -> Result<String> {
    db.write_transaction(|tx| {
        let conn = tx.sqlite();
        conn.execute(CREATE_PROFILE_TABLE, [])
            .map_err(Error::sqlite)?;
        let current: Option<String> = conn
            .query_row(
                "SELECT profile_id FROM dataset_sync_local_meta WHERE singleton = 1",
                [],
                |row| row.get(0),
            )
            .optional()
            .map_err(Error::sqlite)?;
        if let Some(current) = current.filter(|_| !renew) {
            return Ok(current);
        }
        // Restoring a local backup also restores its private standby tables.
        // Keep the old observations isolated until their original binding is
        // available. A replacement profile must never append to that queue.
        if table_exists(conn, "dataset_sync_standby_source")? {
            conn.execute(
                "UPDATE dataset_sync_standby_source SET active=0 WHERE active=1",
                [],
            )
            .map_err(Error::sqlite)?;
        }
        let profile_id = Uuid::new_v4().to_string();
        conn.execute(
            "INSERT INTO dataset_sync_local_meta (singleton, profile_id) VALUES (1, ?1)
             ON CONFLICT(singleton) DO UPDATE SET profile_id = excluded.profile_id",
            [&profile_id],
        )
        .map_err(Error::sqlite)?;
        Ok(profile_id)
    })
}

/// Redact a freshly staged backup copy before it can be sent to PostgreSQL.
/// This function modifies the supplied file and must never receive the active profile path.
pub fn sanitize_backup_snapshot(path: &Path, uploads: super::DatasetUploads) -> Result<()> {
    if !path.is_file() {
        return Err(invalid("同步备份副本不存在。"));
    }
    let mut connection = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(Error::sqlite)?;
    connection
        .execute_batch("PRAGMA secure_delete=ON; PRAGMA journal_mode=DELETE")
        .map_err(Error::sqlite)?;
    let tx = connection.transaction().map_err(Error::sqlite)?;
    if table_exists(&tx, "cookies")? {
        tx.execute("DELETE FROM cookies", [])
            .map_err(Error::sqlite)?;
    }
    if table_exists(&tx, "favorite_screenshot")? {
        // The original screenshot library can relink missing paths by size and SHA-256.
        tx.execute(
            "UPDATE favorite_screenshot SET path = 'vrcx-sync-missing:' || sha256 || ':' || id",
            [],
        )
        .map_err(Error::sqlite)?;
    }
    if table_exists(&tx, "configs")? {
        let keys = {
            let mut stmt = tx
                .prepare("SELECT key FROM configs")
                .map_err(Error::sqlite)?;
            let keys = stmt
                .query_map([], |row| row.get::<_, Option<String>>(0))
                .map_err(Error::sqlite)?
                .collect::<rusqlite::Result<Vec<_>>>()
                .map_err(Error::sqlite)?;
            keys
        };
        for key in keys {
            let portable = key.as_deref().is_some_and(|key| {
                portable_config_key(key)
                    || matches!(
                        key,
                        "config:vrcx_databaseversion" | "config:vrcx_0_databaseversion"
                    )
            });
            if !portable {
                tx.execute("DELETE FROM configs WHERE key IS ?1", [key])
                    .map_err(Error::sqlite)?;
            }
        }
    }
    for table in installed_tables(&tx)? {
        if matches!(classify(&table), TableClass::Unrecognized) {
            return Err(invalid(format!(
                "备份包含未登记的数据表 {table}，无法确认是否可上传。"
            )));
        }
        if !uploads.allows(&table)
            && matches!(classify(&table), TableClass::Business(_, _))
            && !table.starts_with("dataset_sync_")
        {
            let name = quote(&table)?;
            tx.execute(&format!("DELETE FROM {name}"), [])
                .map_err(Error::sqlite)?;
        }
        if table == PROFILE_TABLE
            || table.starts_with("memo_sync_")
            || (table.starts_with("dataset_sync_")
                && !(uploads.profile_history
                    && table.ends_with(crate::profile_history::HISTORY_SUFFIX)))
        {
            let name = quote(&table)?;
            tx.execute(&format!("DROP TABLE {name}"), [])
                .map_err(Error::sqlite)?;
        }
    }
    tx.commit().map_err(Error::sqlite)?;
    connection.execute_batch("VACUUM").map_err(Error::sqlite)?;
    Ok(())
}
