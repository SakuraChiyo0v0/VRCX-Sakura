pub mod dataset;

use std::fmt::Write;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const PROTOCOL_VERSION: u32 = 1;
pub const EPOCH_HEADER: &str = "x-vrcx-sync-epoch";
pub const MAX_KEY_BYTES: usize = 256;
pub const MAX_MEMO_BYTES: usize = 64 * 1024;
pub const MAX_SNAPSHOT_RECORDS: usize = 20_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRecord {
    pub key: String,
    pub memo: Option<String>,
    pub revision: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeRequest {
    pub operation_id: String,
    pub key: String,
    pub memo: Option<String>,
    pub base_revision: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ChangeResponse {
    Applied { record: SyncRecord },
    Conflict { record: Option<SyncRecord> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncInfo {
    pub protocol_version: u32,
    pub workspace_id: String,
    pub epoch: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullResponse {
    pub changes: Vec<SyncRecord>,
    pub next_cursor: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    pub cursor: i64,
    pub records: Vec<SyncRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupRecord {
    pub key: String,
    pub memo: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateBackupRequest {
    pub records: Vec<BackupRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSummary {
    pub id: String,
    pub created_at: String,
    pub record_count: u32,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Backup {
    pub summary: BackupSummary,
    pub records: Vec<BackupRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncApiError {
    pub code: String,
    pub message: String,
}

pub fn backup_checksum(records: &[BackupRecord]) -> Result<String, serde_json::Error> {
    let mut sorted: Vec<_> = records.iter().collect();
    sorted.sort_by(|left, right| left.key.cmp(&right.key));
    let data = serde_json::to_vec(&sorted)?;
    let mut checksum = String::with_capacity(64);
    for byte in Sha256::digest(data) {
        write!(&mut checksum, "{byte:02x}").expect("writing to a String cannot fail");
    }
    Ok(checksum)
}

pub fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= MAX_KEY_BYTES && key.trim() == key && !key.contains('\0')
}

pub fn valid_memo(memo: &str) -> bool {
    !memo.is_empty() && memo.len() <= MAX_MEMO_BYTES && !memo.contains('\0')
}
