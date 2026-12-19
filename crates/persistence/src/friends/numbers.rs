use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};
use vrcx_0_contracts::friend_log::{
    FriendNumberBasis, FriendNumberPreview, FriendNumberRow, FriendNumberSource,
};

use crate::common::{row_i64, row_string, ParamsBuilder};
use crate::database::{DatabaseService, DatabaseWriteTransaction};
use crate::realtime::normalize_user_table_prefix;
use crate::{Error, Result};

#[cfg(test)]
mod tests;

// Stored in configs under a device-only key. Only ids and the before/after numbers
// are needed to undo a restore. The source databases are never attached for writing.
type Backup = BTreeMap<String, (i64, i64)>;

// The dialog receives JSON numbers. Never offer a rounded preview.
const MAX_SAFE_NUMBER: i64 = (1 << 53) - 1;

#[derive(serde::Deserialize, serde::Serialize)]
struct Original {
    numbers: HashMap<String, i64>,
    last_relationship: HashMap<String, i64>,
    highest: i64,
}

fn snapshot_path(db: &DatabaseService, prefix: &str) -> std::path::PathBuf {
    db.db_path()
        .with_file_name(format!("friend-numbers-{prefix}.json"))
}

/// A device-only reference, independent of the single-step undo record.
/// Never overwrite a good reference after a damaged roster is synced.
pub fn save_friend_numbers(db: &DatabaseService, owner: &str) -> Result<bool> {
    use std::io::Write;
    let prefix = normalize_user_table_prefix(owner)?;
    let Some(original) = read_original(db.db_path(), &prefix)? else {
        return Ok(false);
    };
    if original.numbers.is_empty() || original.highest > MAX_SAFE_NUMBER {
        return Ok(false);
    }
    let path = snapshot_path(db, &prefix);
    let bytes = serde_json::to_vec(&(&prefix, original))?;
    let mut file = std::fs::File::create_new(&path)?;
    if let Err(error) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Err(error.into());
    }
    Ok(true)
}

fn read_snapshot(db: &DatabaseService, prefix: &str) -> Result<Option<Original>> {
    let path = snapshot_path(db, prefix);
    if !path.try_exists()? {
        return Ok(None);
    }
    let (account, original): (String, Original) = serde_json::from_slice(&std::fs::read(path)?)?;
    let mut seen = HashSet::new();
    if account != prefix
        || original.highest > MAX_SAFE_NUMBER
        || original
            .numbers
            .iter()
            .any(|(id, n)| id.is_empty() || *n <= 0 || *n > original.highest || !seen.insert(*n))
    {
        return Err(stale());
    }
    Ok(Some(original))
}

pub fn preview_friend_numbers(
    db: &DatabaseService,
    owner: &str,
    source: FriendNumberSource,
) -> Result<Option<FriendNumberPreview>> {
    recover(db, owner, source, None, dirs::config_dir().as_deref())
}

pub fn restore_friend_numbers(
    db: &DatabaseService,
    owner: &str,
    source: FriendNumberSource,
    token: &str,
) -> Result<FriendNumberPreview> {
    recover(
        db,
        owner,
        source,
        Some(token),
        dirs::config_dir().as_deref(),
    )?
    .ok_or_else(stale)
}

fn stale() -> Error {
    Error::InvalidData("Friend numbers changed. Preview again before restoring.".into())
}

fn recover(
    db: &DatabaseService,
    owner: &str,
    source: FriendNumberSource,
    expected: Option<&str>,
    config_dir: Option<&Path>,
) -> Result<Option<FriendNumberPreview>> {
    let prefix = normalize_user_table_prefix(owner)?;
    let original = match source {
        FriendNumberSource::Backup => None,
        FriendNumberSource::Snapshot => {
            let Some(reference) = read_snapshot(db, &prefix)? else {
                return Ok(None);
            };
            Some(reference)
        }
        _ => {
            let Some(dir) = config_dir else {
                return Ok(None);
            };
            let file = if source == FriendNumberSource::Vrcx {
                dir.join("VRCX/VRCX.sqlite3")
            } else {
                dir.join("VRCX-0/VRCX-0.sqlite3")
            };
            if !file.try_exists()? || file.canonicalize()? == db.db_path().canonicalize()? {
                return Ok(None);
            }
            let Some(original) = read_original(&file, &prefix)? else {
                return Ok(None);
            };
            Some(original)
        }
    };
    let backup_key = format!("sakura:friend-numbers:{prefix}");
    db.write_transaction(|tx| {
        let Some(rows) = prepare(tx, &prefix, original.as_ref(), &backup_key)? else {
            return Ok(None);
        };
        let bytes = serde_json::to_vec(&(owner, source, &rows))?;
        let token = URL_SAFE_NO_PAD.encode(Sha256::digest(bytes));
        if let Some(expected) = expected {
            if expected != token || rows.iter().all(|r| r.number == r.previous_number) {
                return Err(stale());
            }
            apply(tx, &prefix, &backup_key, &rows)?;
        }
        Ok(Some(FriendNumberPreview { token, rows }))
    })
}

fn read_original(file: &Path, prefix: &str) -> Result<Option<Original>> {
    let conn = Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .map_err(Error::sqlite)?;
    conn.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN")
        .map_err(Error::sqlite)?;
    let tables: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_schema WHERE type='table' AND name IN (?1,?2)",
            [
                format!("{prefix}_friend_log_current"),
                format!("{prefix}_friend_log_history"),
            ],
            |row| row.get(0),
        )
        .map_err(Error::sqlite)?;
    if tables != 2 {
        return Ok(None);
    }
    let mut stmt = conn
        .prepare(&format!(
            "SELECT user_id, COALESCE(friend_number,0) FROM {prefix}_friend_log_current"
        ))
        .map_err(Error::sqlite)?;
    let mut numbers = HashMap::new();
    let mut seen = HashSet::new();
    let mut highest = 0;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(Error::sqlite)?;
    for row in rows {
        let (id, n) = row.map_err(Error::sqlite)?;
        if id.is_empty() || n <= 0 || !seen.insert(n) || numbers.insert(id, n).is_some() {
            return Ok(None);
        }
        highest = highest.max(n);
    }
    let mut last_relationship = HashMap::new();
    let mut stmt = conn.prepare(&format!(
        "SELECT user_id, COALESCE(MAX(friend_number),0),
            COALESCE(MAX(CASE WHEN type IN ('Unfriend','Friend') THEN ROUND(unixepoch(created_at,'subsec') * 1000) END),0)
         FROM {prefix}_friend_log_history GROUP BY user_id"
    )).map_err(Error::sqlite)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, f64>(2)?,
            ))
        })
        .map_err(Error::sqlite)?;
    for row in rows {
        let (id, n, time) = row.map_err(Error::sqlite)?;
        highest = highest.max(n);
        last_relationship.insert(id, time as i64);
    }
    Ok(Some(Original {
        numbers,
        last_relationship,
        highest,
    }))
}

fn prepare(
    tx: &mut DatabaseWriteTransaction<'_>,
    prefix: &str,
    original: Option<&Original>,
    backup_key: &str,
) -> Result<Option<Vec<FriendNumberRow>>> {
    let mut rows: Vec<_> = tx
        .execute(
            &format!("SELECT user_id,display_name,friend_number FROM {prefix}_friend_log_current"),
            &Default::default(),
        )?
        .iter()
        .map(|r| FriendNumberRow {
            user_id: row_string(r, 0),
            display_name: row_string(r, 1),
            previous_number: row_i64(r, 2),
            number: 0,
            basis: FriendNumberBasis::Original,
        })
        .collect();
    if rows.is_empty()
        || rows
            .iter()
            .any(|r| !(0..=MAX_SAFE_NUMBER).contains(&r.previous_number))
    {
        return Ok(None);
    }
    if let Some(old) = original {
        if !assign_new_numbers(tx, prefix, old, &mut rows)? {
            return Ok(None);
        }
    } else {
        let data = tx.execute(
            "SELECT value FROM configs WHERE key=@key",
            &ParamsBuilder::new().set("key", backup_key).build(),
        )?;
        let Some(value) = data.first() else {
            return Ok(None);
        };
        let backup: Backup = serde_json::from_str(&row_string(value, 0))?;
        if backup.len() != rows.len() {
            return Ok(None);
        }
        for row in &mut rows {
            let Some(&(before, after)) = backup.get(&row.user_id) else {
                return Ok(None);
            };
            if row.previous_number != after || !(0..=MAX_SAFE_NUMBER).contains(&before) {
                return Ok(None);
            }
            row.number = before;
        }
    }
    if rows.iter().any(|row| row.number > MAX_SAFE_NUMBER) {
        return Ok(None);
    }
    rows.sort_by(|a, b| (a.number, &a.user_id).cmp(&(b.number, &b.user_id)));
    Ok(Some(rows))
}

fn assign_new_numbers(
    tx: &mut DatabaseWriteTransaction<'_>,
    prefix: &str,
    old: &Original,
    rows: &mut [FriendNumberRow],
) -> Result<bool> {
    let mut added = HashMap::new();
    let mut removed = HashMap::new();
    let mut retired = HashSet::new();
    // Mixed RFC3339 offsets must be compared as times. Several collectors may
    // observe the same friendship, so keep the first addition after a removal.
    let history = tx.execute(
        &format!("SELECT user_id,type,friend_number,CAST(ROUND(unixepoch(created_at,'subsec') * 1000) AS INTEGER) AS time_ms
            FROM {prefix}_friend_log_history WHERE type IN ('Friend','Unfriend') ORDER BY time_ms,id"),
        &Default::default(),
    )?;
    for event in history {
        let id = row_string(&event, 0);
        let time = row_i64(&event, 3);
        if row_string(&event, 1) == "Unfriend" {
            retired.insert(row_i64(&event, 2));
            if time > 0 {
                added.remove(&id);
                removed.insert(id, time);
            }
        } else if time > 0 {
            // A single refresh can give many additions the same timestamp.
            // Their numbers at the time are better evidence than today's order.
            let number = row_i64(&event, 2);
            added
                .entry(id)
                .or_insert((time, if number > 0 { number } else { i64::MAX }));
        }
    }
    let mut tail = Vec::new();
    for (index, row) in rows.iter_mut().enumerate() {
        let id = &row.user_id;
        let readded = added.contains_key(id) && removed.get(id) > old.last_relationship.get(id);
        if let Some(&n) = old.numbers.get(id).filter(|_| !readded) {
            row.number = n;
        } else {
            let at = added.get(id).copied();
            row.basis = if at.is_some() {
                FriendNumberBasis::Added
            } else {
                FriendNumberBasis::Estimated
            };
            tail.push((
                at.unwrap_or((i64::MAX, i64::MAX)),
                row.previous_number,
                index,
            ));
        }
    }
    if tail.len() == rows.len() || old.highest > MAX_SAFE_NUMBER {
        return Ok(false);
    }
    tail.sort_by(|a, b| (a.0, a.1, &rows[a.2].user_id).cmp(&(b.0, b.1, &rows[b.2].user_id)));
    let mut n = old.highest;
    for (_, _, index) in tail {
        loop {
            n = n.checked_add(1).ok_or_else(stale)?;
            if !retired.contains(&n) {
                break;
            }
        }
        rows[index].number = n;
    }
    Ok(true)
}

fn apply(
    tx: &mut DatabaseWriteTransaction<'_>,
    prefix: &str,
    backup_key: &str,
    rows: &[FriendNumberRow],
) -> Result<()> {
    let backup: Backup = rows
        .iter()
        .map(|r| (r.user_id.clone(), (r.previous_number, r.number)))
        .collect();
    let saved = tx.execute_non_query(
        "INSERT INTO configs (key,value) VALUES (@key,@value) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        &ParamsBuilder::new().set("key",backup_key).set("value",serde_json::to_string(&backup)?).build(),
    )?;
    if saved != 1 {
        return Err(stale());
    }
    for row in rows.iter().filter(|r| r.previous_number != r.number) {
        let affected = tx.execute_non_query(
            &format!("UPDATE {prefix}_friend_log_current SET friend_number=@number WHERE user_id=@id AND COALESCE(friend_number,0)=@previous"),
            &ParamsBuilder::new().set("id",row.user_id.clone()).set("previous",row.previous_number).set("number",row.number).build(),
        )?;
        if affected != 1 {
            return Err(stale());
        }
    }
    Ok(())
}
