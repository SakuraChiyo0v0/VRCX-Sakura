use rusqlite::Connection;

use crate::database::schema::{
    add_column_if_missing, ensure_assistant_tables, ensure_global_store_tables,
    ensure_user_store_tables,
};
use crate::ownership::OwnerId;
use crate::{DatabaseService, Error, Result};

use super::policy::{quote, Family, TablePolicy};

pub(super) fn installed_tables(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name")
        .map_err(Error::sqlite)?;
    let result = stmt
        .query_map([], |row| row.get(0))
        .map_err(Error::sqlite)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Error::sqlite)?;
    Ok(result)
}

pub(super) fn table_exists(conn: &Connection, table: &str) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
        [table],
        |row| row.get(0),
    )
    .map_err(Error::sqlite)
}

pub(super) fn columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn
        .prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")
        .map_err(Error::sqlite)?;
    let columns = stmt
        .query_map([table], |row| row.get(0))
        .map_err(Error::sqlite)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(Error::sqlite)?;
    Ok(columns)
}

pub(super) fn ensure_target_schema(
    db: &DatabaseService,
    table: &str,
    policy: TablePolicy,
    prefix: Option<&str>,
) -> Result<()> {
    use Family::*;
    match policy.family {
        Global => ensure_global_store_tables(db),
        GameLog => crate::game_log::ensure_game_log_tables(db),
        Config => crate::config::ensure_config_table(db),
        Assistant => ensure_assistant_tables(db),
        Browse => crate::browse_history::ensure_browse_history_table(db),
        Bio => {
            crate::profile_bio::ensure_profile_bio_table(
                db,
                &OwnerId::new(prefix.expect("classified account table")),
            )?;
            Ok(())
        }
        ProfileHistory => crate::profile_history::ensure_history_table(
            db,
            prefix.expect("classified account table"),
        ),
        Account => {
            ensure_user_store_tables(db, prefix.expect("classified account table"))?;
            if table.ends_with("_feed_bio") {
                db.ensure_schema_once(&format!("dataset-bio:{table}"), || {
                    for column in ["bio_links", "previous_bio_links"] {
                        add_column_if_missing(db, table, column, "TEXT DEFAULT '[]'")?;
                    }
                    Ok(())
                })?;
            }
            Ok(())
        }
        Legacy => {
            if policy.map_owner {
                ensure_global_store_tables(db)?;
            }
            ensure_legacy(db, table)
        }
    }
}

fn ensure_legacy(db: &DatabaseService, table: &str) -> Result<()> {
    let ddl = match table {
        "favorite_world" => "id INTEGER PRIMARY KEY, created_at TEXT, world_id TEXT, group_name TEXT, sort_order INTEGER",
        "favorite_avatar" => "id INTEGER PRIMARY KEY, created_at TEXT, avatar_id TEXT, group_name TEXT, sort_order INTEGER",
        "favorite_friend" => "id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT, group_name TEXT, owner_id INTEGER NOT NULL DEFAULT 0, sort_order INTEGER",
        name if name.ends_with("_tracked_nonfriends") => "user_id TEXT PRIMARY KEY, display_name TEXT, added_at TEXT",
        name if name.ends_with("_manual_relations_MANUEL") => "user_id_a TEXT, user_id_b TEXT, relation_type TEXT, added_at TEXT, PRIMARY KEY(user_id_a, user_id_b)",
        _ => return Err(super::policy::invalid("同步数据包含未登记的旧表。")),
    };
    let identifier = quote(table)?;
    db.ensure_schema_once(&format!("dataset-legacy:{table}"), || {
        db.execute_non_query(
            &format!("CREATE TABLE IF NOT EXISTS {identifier} ({ddl})"),
            &Default::default(),
        )?;
        Ok(())
    })
}
