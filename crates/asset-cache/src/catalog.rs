use crate::scan::{valid_hex, Inventory};
use serde::{Deserialize, Serialize};
use specta::Type;

/// Only stable resource identifiers are shared. URLs, signatures, local paths
/// and the contents of the game logs do not belong in the index.
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorldMapping {
    pub directory: String,
    pub version: String,
    pub world_id: String,
    pub name: String,
    pub checked_at: i64,
}

impl WorldMapping {
    pub fn valid(&self) -> bool {
        valid_hex(&self.directory, 16)
            && !self.directory.bytes().any(|c| c.is_ascii_lowercase())
            && valid_hex(&self.version, 32)
            && !self.version.bytes().any(|c| c.is_ascii_uppercase())
            && &self.version[8..24] == "0000000000000000"
            && &self.version[..8] != "00000000"
            && &self.version[24..] != "00000000"
            && self.world_id.strip_prefix("wrld_").is_some_and(|s| {
                s.len() == 36
                    && s.bytes().enumerate().all(|(index, b)| {
                        if matches!(index, 8 | 13 | 18 | 23) {
                            b == b'-'
                        } else {
                            b.is_ascii_hexdigit()
                        }
                    })
            })
            && !self.name.trim().is_empty()
            && self.name.len() <= 512
            && !self.name.contains(char::is_control)
            && (1..=4_102_444_800).contains(&self.checked_at)
    }
}

pub fn valid_store_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheStore {
    pub id: String,
    pub label: String,
    pub scanned_at: i64,
    pub online: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CacheSnapshot {
    pub store: CacheStore,
    pub inventory: Inventory,
    pub mappings: Vec<WorldMapping>,
    /// Process-local scan identity, including for read-only network mounts.
    pub local_root: Option<String>,
    /// Opaque identifier for the scanned root or the live, opt-in storage worker.
    pub cleanup_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StoreList {
    pub workspace: String,
    pub stores: Vec<CacheStore>,
}
