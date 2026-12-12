use super::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use specta::Type;

/// Device-local permissions for outgoing changes, including retries and cloud backups.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, Type, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DatasetUploads {
    pub assistant: bool,
    pub memos: bool,
    pub profile_history: bool,
}

impl Default for DatasetUploads {
    fn default() -> Self {
        Self {
            assistant: false,
            memos: true,
            profile_history: false,
        }
    }
}

fn is_memo(table: &str) -> bool {
    matches!(table, "memos" | "world_memos" | "avatar_memos") || table.ends_with("_notes")
}

impl DatasetUploads {
    pub const ALL: Self = Self {
        assistant: true,
        memos: true,
        profile_history: true,
    };

    pub fn allows(self, table: &str) -> bool {
        match table {
            "assistant_session" | "assistant_message" => self.assistant,
            _ if is_memo(table) => self.memos,
            _ if table.ends_with(crate::profile_history::HISTORY_SUFFIX) => self.profile_history,
            _ => true,
        }
    }
}

#[derive(Clone, Default, Debug, Deserialize, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DatasetAccountPreview {
    pub account: Option<String>,
    pub sessions: u32,
    pub messages: u32,
    pub memos: u32,
    pub profile_history: u32,
    pub browsing: u32,
    pub logs: u32,
    pub other: u32,
}

impl DatasetAccountPreview {
    pub fn selected(&self, scope: DatasetUploads) -> u32 {
        self.browsing
            + self.logs
            + self.other
            + if scope.assistant {
                self.sessions + self.messages
            } else {
                0
            }
            + if scope.memos { self.memos } else { 0 }
            + if scope.profile_history {
                self.profile_history
            } else {
                0
            }
    }
}

fn owner(table: &str, row: &Value) -> Option<String> {
    let id = match table {
        "browse_history" => row.get("owner_user_id")?,
        "vrcx0_favorite_item" => {
            let group: Value = serde_json::from_str(row.get("group_id")?.as_str()?).ok()?;
            return group.get("owner")?.as_str().map(str::to_owned);
        }
        _ => row.get("owner_id")?,
    };
    id.as_str().filter(|id| !id.is_empty()).map(str::to_owned)
}

impl DatasetSnapshot {
    /// Count canonical records after duplicate folding. Message ownership is on the parent session.
    pub fn account_preview(&self) -> Result<Vec<DatasetAccountPreview>> {
        let mut sessions = BTreeMap::new();
        let mut names = BTreeMap::new();
        for item in self
            .rows
            .iter()
            .filter(|r| r.key.table == "assistant_session")
        {
            let row: Value = serde_json::from_str(item.row.as_deref().unwrap_or("null"))?;
            if let (Some(id), Some(account)) = (row["id"].as_str(), owner(&item.key.table, &row)) {
                sessions.insert(id.to_owned(), account);
            }
        }
        let mut groups = BTreeMap::<Option<String>, DatasetAccountPreview>::new();
        for item in &self.rows {
            let table = item.key.table.as_str();
            let TableClass::Business(policy, prefix) = classify(table) else {
                continue;
            };
            let account = if let Some(prefix) = prefix {
                Some(prefix.to_owned())
            } else if policy.map_owner
                || matches!(
                    table,
                    "assistant_message" | "browse_history" | "vrcx0_favorite_item"
                )
            {
                let row: Value = serde_json::from_str(item.row.as_deref().unwrap_or("null"))?;
                let account = if table == "assistant_message" {
                    row["session_id"]
                        .as_str()
                        .and_then(|id| sessions.get(id))
                        .cloned()
                } else {
                    owner(table, &row)
                };
                account.map(|account| {
                    let normalized = crate::realtime::normalize_user_table_prefix(&account)
                        .unwrap_or_else(|_| account.clone());
                    names.insert(normalized.clone(), account);
                    normalized
                })
            } else {
                None
            };
            let counts = groups.entry(account).or_default();
            match table {
                "assistant_message" => counts.messages += 1,
                "assistant_session" => counts.sessions += 1,
                "browse_history" => counts.browsing += 1,
                _ if policy.family == policy::Family::GameLog => counts.logs += 1,
                _ if policy.family == policy::Family::ProfileHistory => counts.profile_history += 1,
                _ if is_memo(table) => counts.memos += 1,
                _ => counts.other += 1,
            }
        }
        Ok(groups
            .into_iter()
            .map(|(account, mut counts)| {
                counts.account = account.map(|id| names.remove(&id).unwrap_or(id));
                counts
            })
            .collect())
    }
}

/// Resolve a page of hashed identities using the remote row's first key column.
/// For remote deletions only the digest remains, so restrict fallback scans to those tables.
pub fn lookup_conflicts(
    db: &DatabaseService,
    remote: &[DatasetRow],
) -> Result<BTreeMap<DatasetKey, String>> {
    if !db.is_main_mode() {
        return Err(invalid("数据库正在升级或恢复，暂缓读取冲突。"));
    }
    let conn = Connection::open_with_flags(
        db.db_path(),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(Error::sqlite)?;
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .map_err(Error::sqlite)?;
    let tx = conn.unchecked_transaction().map_err(Error::sqlite)?;
    let refs = ReferenceMap::read(&tx)?;
    let mut tables = BTreeMap::<&str, Vec<&DatasetRow>>::new();
    for row in remote {
        tables.entry(&row.key.table).or_default().push(row);
    }
    let mut result = BTreeMap::new();
    for (table, page) in tables {
        let TableClass::Business(policy, _) = classify(table) else {
            return Err(invalid("无法识别冲突记录。"));
        };
        if !schema::table_exists(&tx, table)? {
            continue;
        }
        let mut rows = if page.iter().any(|r| r.row.is_none()) {
            read_rows(&tx, table, policy, &refs)?
        } else {
            let parsed = page
                .iter()
                .filter_map(|r| r.row.as_deref())
                .map(CanonicalRow::from_json)
                .collect::<Result<Vec<_>>>()?;
            read_matching_rows(
                &tx,
                table,
                policy,
                &refs,
                &parsed.iter().collect::<Vec<_>>(),
            )?
        };
        for row in page {
            if let Some(local) = rows.remove(&row.key) {
                result.insert(row.key.clone(), local.json);
            }
        }
    }
    Ok(result)
}
