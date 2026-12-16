//! A cleanup names a previously observed version, never a filesystem path.
//! The caller supplies an authenticated, freshly checked Windows mapping.
use crate::{
    catalog::WorldMapping,
    scan::{metadata, read_entry, valid_hex, verify_markers, Entry, Inventory, PackageKind},
};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::Path,
};

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CacheCleanupItem {
    pub entry: Entry,
    pub current: WorldMapping,
    /// True only for an explicit choice that warned about a possible re-download.
    pub allow_missing_current: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum CacheCleanupStatus {
    Removed,
    Locked,
    Changed,
    Expired,
    MissingCurrent,
    Unsafe,
    Failed,
}

fn version(key: &str) -> Option<(u32, u32)> {
    if !valid_hex(key, 32)
        || key.bytes().any(|c| c.is_ascii_uppercase())
        || &key[8..24] != "0000000000000000"
    {
        return None;
    }
    let file = u32::from_str_radix(&key[24..], 16).ok()?.swap_bytes();
    let variant = u32::from_str_radix(&key[..8], 16).ok()?.swap_bytes();
    (file > 0 && variant > 0).then_some((file, variant))
}

impl CacheCleanupItem {
    fn valid(&self) -> bool {
        let entry = &self.entry;
        let link = &self.current;
        entry.directory == link.directory
            && link.valid()
            && entry.kind == PackageKind::World
            && entry.complete
            && !entry.locked
            && entry.bytes >= 128
            && entry.modified >= 0
            && entry.touched.is_some_and(|t| t > 0)
            && matches!((version(&entry.version),version(&link.version)),(Some(old),Some(new)) if old < new)
    }

    fn fresh(&self, now: i64) -> bool {
        (now - 300..=now + 30).contains(&self.current.checked_at)
    }

    pub fn in_inventory(&self, inventory: &Inventory) -> bool {
        let current = inventory
            .entries
            .iter()
            .find(|e| e.directory == self.entry.directory && e.version == self.current.version);
        inventory.entries.contains(&self.entry)
            && match current {
                None => self.allow_missing_current,
                Some(e) => {
                    !self.allow_missing_current
                        && e.complete
                        && !e.locked
                        && e.kind == PackageKind::World
                }
            }
    }
}

pub fn valid_request(items: &[CacheCleanupItem], now: i64) -> bool {
    coherent(items) && items.iter().all(|item| item.fresh(now))
}

fn coherent(items: &[CacheCleanupItem]) -> bool {
    if items.is_empty() || items.len() > 1024 {
        return false;
    }
    let mut versions = HashSet::new();
    let mut worlds = HashMap::new();
    items.iter().all(|item| {
        let link = &item.current;
        let expected = (&link.world_id, &link.version);
        item.valid()
            && versions.insert((&item.entry.directory, &item.entry.version))
            && *worlds.entry(&link.directory).or_insert(expected) == expected
    })
}

fn plain_dir(path: &Path) -> bool {
    metadata(path).is_ok_and(|m| m.is_some_and(|m| m.is_dir()))
}

fn inspect_version(
    dir: &Path,
    path: &Path,
    item: &CacheCleanupItem,
) -> Result<(), CacheCleanupStatus> {
    use CacheCleanupStatus::*;
    if !plain_dir(dir) || !plain_dir(path) {
        return Err(Changed);
    }
    if !matches!(metadata(&path.join("__lock")), Ok(None)) {
        return Err(Locked);
    }
    for file in fs::read_dir(path).map_err(|_| Failed)? {
        let file = file.map_err(|_| Failed)?;
        if !matches!(file.file_name().to_str(), Some("__data" | "__info"))
            || !metadata(&file.path()).is_ok_and(|m| m.is_some_and(|m| m.is_file()))
        {
            return Err(Unsafe);
        }
    }
    let original = &item.entry;
    let disk = read_entry(path, &original.directory, &original.version).map_err(|_| Changed)?;
    if &disk != original {
        return Err(if disk.locked { Locked } else { Changed });
    }
    let current = dir.join(&item.current.version);
    if item.allow_missing_current {
        // Consent was given for an absent current version. A new directory
        // may be an active download from another client, even without a lock.
        match metadata(&current) {
            Ok(None) => {}
            Ok(Some(m)) if m.is_dir() => {
                return Err(if matches!(metadata(&current.join("__lock")), Ok(None)) {
                    Changed
                } else {
                    Locked
                });
            }
            _ => return Err(Unsafe),
        }
    } else if !plain_dir(&current)
        || !read_entry(&current, &original.directory, &item.current.version)
            .is_ok_and(|e| e.complete && !e.locked && e.kind == PackageKind::World)
    {
        return Err(MissingCurrent);
    }
    Ok(())
}

fn remove_version(root: &Path, item: &CacheCleanupItem) -> Result<(), CacheCleanupStatus> {
    use CacheCleanupStatus::*;
    if !plain_dir(root) || verify_markers(root).is_err() {
        return Err(Unsafe);
    }
    if !item.fresh(chrono::Utc::now().timestamp()) {
        return Err(Expired);
    }
    let dir = root.join(&item.entry.directory);
    let path = dir.join(&item.entry.version);
    inspect_version(&dir, &path, item)?;
    // Isolate exactly one version. A game re-creating its normal path while
    // cleanup runs must never have the new directory or its files removed.
    let staged = dir.join(format!(".sakura-cleanup-{}", uuid::Uuid::new_v4()));
    if !matches!(metadata(&staged), Ok(None)) {
        return Err(Unsafe);
    }
    fs::rename(&path, &staged).map_err(|_| Failed)?;
    let check = inspect_version(&dir, &staged, item).and_then(|()| {
        if !item.fresh(chrono::Utc::now().timestamp()) {
            return Err(Expired);
        }
        if !plain_dir(root) || verify_markers(root).is_err() {
            return Err(Unsafe);
        }
        if !matches!(metadata(&staged.join("__lock")), Ok(None)) {
            return Err(Locked);
        }
        fs::remove_file(staged.join("__data")).map_err(|_| Failed)
    });
    if let Err(reason) = check {
        if !matches!(metadata(&path), Ok(None)) || fs::rename(&staged, &path).is_err() {
            return Err(Failed);
        }
        return Err(reason);
    }
    // Never recursively remove a directory that might contain unrelated files.
    fs::remove_file(staged.join("__info")).map_err(|_| Failed)?;
    fs::remove_dir(staged).map_err(|_| Failed)
}

pub fn clean_versions(
    root: &Path,
    items: &[CacheCleanupItem],
) -> io::Result<Vec<CacheCleanupStatus>> {
    if !coherent(items) || !plain_dir(root) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    verify_markers(root)?;
    Ok(items
        .iter()
        .map(|item| match remove_version(root, item) {
            Ok(()) => CacheCleanupStatus::Removed,
            Err(status) => status,
        })
        .collect())
}
