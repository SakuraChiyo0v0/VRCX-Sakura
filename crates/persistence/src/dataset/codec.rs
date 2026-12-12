use std::collections::{BTreeMap, BTreeSet};

use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{params_from_iter, types::Value as SqlValue, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;
use vrcx_0_sync_protocol::dataset::DatasetKey;

use crate::{Error, Result};

use super::policy::{invalid, portable_config_key, quote, References, TablePolicy};
use super::schema::{columns, table_exists};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum Cell {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob { blob: String },
}

impl Cell {
    fn from_sql(value: SqlValue) -> Self {
        match value {
            SqlValue::Null => Self::Null,
            SqlValue::Integer(value) => Self::Integer(value),
            SqlValue::Real(value) => Self::Real(value),
            SqlValue::Text(value) => Self::Text(value),
            SqlValue::Blob(value) => Self::Blob {
                blob: STANDARD.encode(value),
            },
        }
    }

    fn to_sql(&self) -> Result<SqlValue> {
        Ok(match self {
            Self::Null => SqlValue::Null,
            Self::Integer(value) => SqlValue::Integer(*value),
            Self::Real(value) if value.is_finite() => SqlValue::Real(*value),
            Self::Real(_) => return Err(invalid("同步字段包含非有限数值。")),
            Self::Text(value) => SqlValue::Text(value.clone()),
            Self::Blob { blob } => SqlValue::Blob(
                STANDARD
                    .decode(blob)
                    .map_err(|_| invalid("同步字段包含无效二进制编码。"))?,
            ),
        })
    }

    fn text(&self) -> Result<&str> {
        match self {
            Self::Text(text) => Ok(text),
            _ => Err(invalid("同步字段需要文本标识。")),
        }
    }

    fn integer(&self) -> Result<i64> {
        match self {
            Self::Integer(value) => Ok(*value),
            _ => Err(invalid("同步字段需要整数编号。")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(super) struct CanonicalRow(BTreeMap<String, Cell>);

impl CanonicalRow {
    pub(super) fn from_json(value: &str) -> Result<Self> {
        let row: Self = serde_json::from_str(value)?;
        if serde_json::to_string(&row)? != value {
            return Err(invalid("同步记录不是标准编码，可能来自不兼容的应用版本。"));
        }
        Ok(row)
    }

    pub(super) fn owner_prefix(&self) -> Result<Option<String>> {
        match self.get("owner_id")? {
            Cell::Null => Ok(None),
            Cell::Text(user) => crate::realtime::normalize_user_table_prefix(user).map(Some),
            _ => Err(invalid("同步记录的账号格式无效。")),
        }
    }

    fn get(&self, column: &str) -> Result<&Cell> {
        self.0
            .get(column)
            .ok_or_else(|| invalid(format!("同步记录缺少 {column} 字段。")))
    }

    pub(super) fn key(&self, table: &str, policy: TablePolicy) -> Result<DatasetKey> {
        let key = policy
            .identity
            .iter()
            .map(|column| self.get(column))
            .collect::<Result<Vec<_>>>()?;
        if key.iter().all(|part| **part == Cell::Null) {
            return Err(invalid(format!("数据表 {table} 含有空白业务标识。")));
        }
        let identity = Sha256::digest(serde_json::to_vec(&key)?);
        Ok(DatasetKey {
            table: table.to_owned(),
            identity: crate::profile_backup::sha256_hex(identity),
        })
    }

    pub(super) fn validate(&self, key: &DatasetKey, policy: TablePolicy) -> Result<()> {
        if self.key(&key.table, policy)? != *key {
            return Err(invalid("同步记录内容与业务标识不一致。"));
        }
        if key.table == "configs" && !portable_config_key(self.get("key")?.text()?) {
            return Err(invalid("该设置只允许保存在本设备。"));
        }
        if key.table == "favorite_screenshot" {
            validate_screenshot(self)?;
            if self.0.contains_key("path") {
                return Err(invalid("截图收藏不得携带上传设备的本机路径。"));
            }
        }
        if policy
            .generated_id
            .is_some_and(|column| self.0.contains_key(column))
        {
            return Err(invalid("同步记录不能携带其他设备的 SQLite 行编号。"));
        }
        Ok(())
    }
}

#[derive(Debug)]
pub(super) struct LocalRow {
    pub json: String,
    locators: Vec<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
struct GroupKey {
    kind: String,
    owner: Option<String>,
    name: String,
}

#[derive(Default)]
pub(super) struct ReferenceMap {
    owners: BTreeMap<i64, String>,
    owner_ids: BTreeMap<String, i64>,
    groups: BTreeMap<i64, GroupKey>,
    group_ids: BTreeMap<GroupKey, i64>,
}

impl ReferenceMap {
    pub(super) fn read(conn: &Connection) -> Result<Self> {
        let mut index = Self::default();
        if table_exists(conn, "owners")? {
            let mut stmt = conn
                .prepare("SELECT id, user_id FROM owners")
                .map_err(Error::sqlite)?;
            for record in stmt
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .map_err(Error::sqlite)?
            {
                let (id, user): (i64, String) = record.map_err(Error::sqlite)?;
                index.owners.insert(id, user.clone());
                index.owner_ids.insert(user, id);
            }
        }
        if table_exists(conn, "vrcx0_favorite_group")? {
            let mut stmt = conn
                .prepare("SELECT id, kind, owner_id, name FROM vrcx0_favorite_group")
                .map_err(Error::sqlite)?;
            for group in stmt
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .map_err(Error::sqlite)?
            {
                let (id, kind, owner, name) = group.map_err(Error::sqlite)?;
                let group = GroupKey {
                    kind,
                    owner: index.owner_name(owner)?.cloned(),
                    name,
                };
                index.group_ids.insert(group.clone(), id);
                index.groups.insert(id, group);
            }
        }
        Ok(index)
    }

    fn owner_name(&self, id: i64) -> Result<Option<&String>> {
        if id == 0 {
            return Ok(None);
        }
        self.owners
            .get(&id)
            .map(Some)
            .ok_or_else(|| invalid("本地数据库包含无法还原账号归属的历史记录。"))
    }

    fn owner_id(&mut self, conn: &Connection, owner: &Cell) -> Result<i64> {
        match owner {
            Cell::Null => Ok(0),
            Cell::Text(owner) if !owner.trim().is_empty() && owner.trim() == owner => {
                if let Some(id) = self.owner_ids.get(owner) {
                    return Ok(*id);
                }
                conn.execute("INSERT OR IGNORE INTO owners(user_id) VALUES (?1)", [owner])
                    .map_err(Error::sqlite)?;
                let id = conn
                    .query_row("SELECT id FROM owners WHERE user_id = ?1", [owner], |row| {
                        row.get(0)
                    })
                    .map_err(Error::sqlite)?;
                self.owners.insert(id, owner.clone());
                self.owner_ids.insert(owner.clone(), id);
                Ok(id)
            }
            _ => Err(invalid("同步记录的账号归属无效。")),
        }
    }

    fn group(&self, id: i64) -> Result<&GroupKey> {
        self.groups
            .get(&id)
            .ok_or_else(|| invalid("本地收藏条目缺少所属分组，无法生成跨端记录。"))
    }

    fn group_key(row: &CanonicalRow) -> Result<GroupKey> {
        let owner = match row.get("owner_id")? {
            Cell::Null => None,
            owner => Some(owner.text()?.to_owned()),
        };
        Ok(GroupKey {
            kind: row.get("kind")?.text()?.to_owned(),
            owner,
            name: row.get("name")?.text()?.to_owned(),
        })
    }
}

pub(super) fn read_rows(
    conn: &Connection,
    table: &str,
    policy: TablePolicy,
    references: &ReferenceMap,
) -> Result<BTreeMap<DatasetKey, LocalRow>> {
    read_rows_filtered(conn, table, policy, references, None)
}

pub(super) fn read_matching_rows(
    conn: &Connection,
    table: &str,
    policy: TablePolicy,
    references: &ReferenceMap,
    candidates: &[&CanonicalRow],
) -> Result<BTreeMap<DatasetKey, LocalRow>> {
    let column = policy.identity[0];
    let mut values = Vec::new();
    for row in candidates {
        let value = row.get(column)?;
        let local = match column {
            "owner_id" if policy.map_owner => match value {
                Cell::Null => Some(SqlValue::Integer(0)),
                owner => references
                    .owner_ids
                    .get(owner.text()?)
                    .copied()
                    .map(SqlValue::Integer),
            },
            "group_id" if policy.references == References::FavoriteItem => {
                let key: GroupKey = serde_json::from_str(value.text()?)?;
                references
                    .group_ids
                    .get(&key)
                    .copied()
                    .map(SqlValue::Integer)
            }
            _ => Some(value.to_sql()?),
        };
        values.extend(local);
    }

    let mut rows = BTreeMap::new();
    for chunk in values.chunks(500) {
        rows.extend(read_rows_filtered(
            conn,
            table,
            policy,
            references,
            Some((column, chunk)),
        )?);
    }
    Ok(rows)
}

fn read_rows_filtered(
    conn: &Connection,
    table: &str,
    policy: TablePolicy,
    references: &ReferenceMap,
    filter: Option<(&str, &[SqlValue])>,
) -> Result<BTreeMap<DatasetKey, LocalRow>> {
    let cols = columns(conn, table)?;
    if cols.is_empty() {
        return Ok(BTreeMap::new());
    }
    let identifier = quote(table)?;
    let projection = cols
        .iter()
        .map(|col| quote(col))
        .collect::<Result<Vec<_>>>()?
        .join(", ");
    let (where_clause, parameters) = if let Some((column, values)) = filter {
        let column = quote(column)?;
        let list = std::iter::repeat_n("?", values.len())
            .collect::<Vec<_>>()
            .join(", ");
        let nulls = if values.contains(&SqlValue::Null) {
            format!(" OR {column} IS NULL")
        } else {
            String::new()
        };
        (format!(" WHERE {column} IN ({list}){nulls}"), values)
    } else {
        (String::new(), &[][..])
    };
    let mut stmt = conn
        .prepare(&format!(
            "SELECT rowid, {projection} FROM {identifier}{where_clause} ORDER BY rowid"
        ))
        .map_err(Error::sqlite)?;
    let mut raw = stmt
        .query(params_from_iter(parameters))
        .map_err(Error::sqlite)?;
    let mut rows = BTreeMap::<DatasetKey, LocalRow>::new();
    while let Some(raw_row) = raw.next().map_err(Error::sqlite)? {
        let locator = raw_row.get(0).map_err(Error::sqlite)?;
        let mut data = BTreeMap::new();
        for (index, column) in cols.iter().enumerate() {
            if policy.generated_id != Some(column.as_str()) {
                let value = raw_row
                    .get::<_, SqlValue>(index + 1)
                    .map_err(Error::sqlite)?;
                data.insert(column.to_owned(), Cell::from_sql(value));
            }
        }
        let mut row = CanonicalRow(data);
        if table == "configs" && !portable_config_key(row.get("key")?.text()?) {
            continue;
        }
        adapt_local_record(table, policy, &mut row, references)?;
        let key = row.key(table, policy)?;
        let json = serde_json::to_string(&row)?;
        if let Some(prev) = rows.get_mut(&key) {
            if prev.json != json {
                let previous = CanonicalRow::from_json(&prev.json)?;
                if choose_duplicate(table, &previous, &row)? {
                    prev.json = json;
                }
            }
            prev.locators.push(locator);
        } else {
            rows.insert(
                key,
                LocalRow {
                    json,
                    locators: vec![locator],
                },
            );
        }
    }
    Ok(rows)
}

fn choose_duplicate(table: &str, previous: &CanonicalRow, next: &CanonicalRow) -> Result<bool> {
    if table == "favorite_screenshot" {
        // Several paths may refer to one image; preserve the earliest recorded favorite.
        return Ok(next.get("created_at")?.text()? < previous.get("created_at")?.text()?);
    }
    if (table.ends_with("_feed_gps") || table.ends_with("_feed_online_offline"))
        && previous
            .0
            .iter()
            .filter(|(column, _)| *column != "time")
            .eq(next.0.iter().filter(|(column, _)| *column != "time"))
    {
        // Older profiles can hold multiple observations of one event with a partially
        // filled duration. Merge identical observations using the longest recorded time.
        let duration = |row: &CanonicalRow| match row.0.get("time") {
            None | Some(Cell::Null) => Ok(None),
            Some(value) => value.integer().map(Some),
        };
        return Ok(duration(next)? > duration(previous)?);
    }
    Err(invalid(format!(
        "数据表 {table} 中多条不同记录使用了同一业务键。"
    )))
}

pub(super) fn adapt_local_record(
    table: &str,
    policy: TablePolicy,
    row: &mut CanonicalRow,
    references: &ReferenceMap,
) -> Result<()> {
    if table == "favorite_screenshot" {
        row.0.remove("path");
        validate_screenshot(row)?;
    }
    if policy.map_owner {
        let id = row
            .0
            .get("owner_id")
            .map(Cell::integer)
            .transpose()?
            .unwrap_or(0);
        let owner = references
            .owner_name(id)?
            .map_or(Cell::Null, |owner| Cell::Text(owner.clone()));
        row.0.insert("owner_id".into(), owner);
    }
    if policy.references == References::FavoriteItem {
        let id = row.get("group_id")?.integer()?;
        let group = references.group(id)?;
        row.0
            .insert("group_id".into(), Cell::Text(serde_json::to_string(group)?));
    }
    if table.ends_with("_feed_bio") {
        for column in ["bio_links", "previous_bio_links"] {
            let value = row.0.entry(column.into()).or_insert(Cell::Null);
            if *value == Cell::Null {
                *value = Cell::Text("[]".into());
            }
        }
    }
    if table == "gamelog_location" {
        if let Some(legacy) = row.0.remove("groupName") {
            let value = row.0.entry("group_name".into()).or_insert(Cell::Null);
            if *value == Cell::Null || *value == Cell::Text(String::new()) {
                *value = legacy;
            }
        }
    }
    Ok(())
}

fn validate_screenshot(row: &CanonicalRow) -> Result<()> {
    let hash = row.get("sha256")?.text()?;
    if hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid("截图收藏的 SHA-256 校验值无效。"));
    }
    if row.get("size_bytes")?.integer()? < 0 {
        return Err(invalid("截图收藏文件大小无效。"));
    }
    row.get("created_at")?.text()?;
    Ok(())
}

pub(super) fn apply_row(
    conn: &Connection,
    table: &str,
    policy: TablePolicy,
    before: Option<&LocalRow>,
    after: Option<&CanonicalRow>,
    references: &mut ReferenceMap,
) -> Result<Option<()>> {
    let identifier = quote(table)?;
    let Some(after) = after else {
        if let Some(before) = before {
            for id in &before.locators {
                if table == "vrcx0_favorite_group" {
                    let has_dependents: bool = conn
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM vrcx0_favorite_item WHERE group_id = ?1)",
                            [id],
                            |row| row.get(0),
                        )
                        .map_err(Error::sqlite)?;
                    if has_dependents {
                        return Ok(None);
                    }
                    if let Some(key) = references.groups.remove(id) {
                        references.group_ids.remove(&key);
                    }
                }
                conn.execute(&format!("DELETE FROM {identifier} WHERE rowid = ?1"), [id])
                    .map_err(Error::sqlite)?;
            }
        }
        return Ok(Some(()));
    };
    let known: BTreeSet<_> = columns(conn, table)?.into_iter().collect();
    let mut local = BTreeMap::<String, SqlValue>::new();
    for (column, value) in &after.0 {
        if !known.contains(column) {
            return Err(invalid(format!(
                "当前版本的数据表 {table} 无法接收字段 {column}。"
            )));
        }
        let value = match column.as_str() {
            "owner_id" if policy.map_owner => SqlValue::Integer(references.owner_id(conn, value)?),
            "group_id" if policy.references == References::FavoriteItem => {
                let key: GroupKey = serde_json::from_str(value.text()?)?;
                let Some(id) = references.group_ids.get(&key) else {
                    return Ok(None);
                };
                SqlValue::Integer(*id)
            }
            _ => value.to_sql()?,
        };
        local.insert(column.clone(), value);
    }
    if before.is_none() && table == "favorite_screenshot" {
        let hash = after.get("sha256")?.text()?;
        local.insert(
            "path".into(),
            SqlValue::Text(format!("vrcx-sync-missing:{hash}")),
        );
    }
    if before.is_none() && table == "favorite_group_collection" {
        local.insert("id".into(), SqlValue::Text(Uuid::new_v4().to_string()));
    }
    let columns = local
        .keys()
        .map(|name| quote(name))
        .collect::<Result<Vec<_>>>()?;
    let id = if let Some(before) = before {
        let assignments = columns
            .iter()
            .map(|column| format!("{column} = ?"))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!("UPDATE {identifier} SET {assignments} WHERE rowid = ?");
        for id in &before.locators {
            conn.execute(
                &sql,
                params_from_iter(local.values().cloned().chain([SqlValue::Integer(*id)])),
            )
            .map_err(Error::sqlite)?;
        }
        before.locators[0]
    } else {
        let values = std::iter::repeat_n("?", columns.len())
            .collect::<Vec<_>>()
            .join(", ");
        let columns = columns.join(", ");
        let sql = format!("INSERT INTO {identifier} ({columns}) VALUES ({values})");
        conn.execute(&sql, params_from_iter(local.values()))
            .map_err(Error::sqlite)?;
        conn.last_insert_rowid()
    };
    if table == "vrcx0_favorite_group" {
        let key = ReferenceMap::group_key(after)?;
        if let Some(previous) = references.groups.insert(id, key.clone()) {
            references.group_ids.remove(&previous);
        }
        references.group_ids.insert(key, id);
    }
    Ok(Some(()))
}
