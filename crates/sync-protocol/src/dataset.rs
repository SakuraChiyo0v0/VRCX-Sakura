pub mod collection;
pub mod event;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DatasetKey {
    pub table: String,
    pub identity: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetRow {
    pub key: DatasetKey,
    /// Canonical JSON from the local dataset adapter. None represents a deletion.
    pub row: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetRecord {
    pub revision: i64,
    pub row: DatasetRow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetMutation {
    pub operation_id: String,
    /// Stable identity of the profile that observed a new feed row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    pub base_revision: i64,
    pub row: DatasetRow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DatasetPushResult {
    Applied(DatasetRecord),
    Coalesced(DatasetRecord),
    Conflict(Option<DatasetRecord>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatasetBackupSummary {
    pub id: String,
    pub created_at: String,
    pub byte_len: u64,
    pub sha256: String,
}
