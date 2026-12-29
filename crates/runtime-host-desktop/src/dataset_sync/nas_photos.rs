//! Existing NAS library. No filesystem writes, marker files or original hashes.
use super::{
    open_connection_parameters, Binding, DatasetError, DatasetSyncRuntime, Journal, Remote, Result,
};
use rusqlite::{Connection, OpenFlags};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::Path,
};
use vrcx_0_core::screenshots::ScreenshotLibraryScanStatus;
use vrcx_0_media::screenshot_thumbnail::unix_time_millis;
use vrcx_0_outbound_adapters::screenshots::index_cache::{self, ScreenshotLibraryEntry};
use vrcx_0_outbound_adapters::screenshots::{
    screenshot_image_content_type, screenshot_library_entry_from_path,
};
use vrcx_0_persistence::screenshot_cache::MetadataCacheDb;
use vrcx_0_sync_postgres::dataset::nas_photos::{DirectoryCheck, Months, Revision, Versions};
use vrcx_0_sync_postgres::dataset::DatasetStore;

mod reader;

fn invalid() -> DatasetError {
    DatasetError::Context("NAS 照片索引不可用，检查主目录、同步空间及本机索引".into())
}
fn readonly(path: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    Ok(c)
}
fn binding(base: &Path) -> Result<Binding> {
    Journal(readonly(&base.join("dataset-sync-state.sqlite3"))?)
        .binding()?
        .filter(|b| !b.paused && !b.connection.is_empty())
        .ok_or_else(invalid)
}
fn month(s: &str) -> bool {
    s.len() == 7
        && s.as_bytes()[4] == b'-'
        && s.as_bytes()[..4].iter().all(u8::is_ascii_digit)
        && s.as_bytes()[5..].iter().all(u8::is_ascii_digit)
        && matches!(s[5..].parse::<u8>(), Ok(1..=12))
}
fn fingerprint(s: String) -> String {
    use std::fmt::Write;
    Sha256::digest(s)
        .iter()
        .fold(String::with_capacity(64), |mut out, b| {
            write!(out, "{b:02x}").unwrap();
            out
        })
}
fn source(root: &str) -> Result<String> {
    if !root.starts_with(r"\\")
        || root.starts_with(r"\\?\")
        || root.starts_with(r"\\.\")
        || root[2..]
            .split('\\')
            .any(|s| s.is_empty() || s == ".." || s == ".")
    {
        return Err(invalid());
    }
    Ok(fingerprint(root.to_lowercase()))
}
fn id(v: &Value, prefix: &str) -> Option<String> {
    let s = v.as_str()?;
    let tail = s.strip_prefix(prefix)?;
    (tail.len() == 36
        && tail.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        }))
    .then(|| s.to_owned())
}
fn record(rel: &str, e: &ScreenshotLibraryEntry) -> Value {
    let meta = e
        .metadata_json
        .as_deref()
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .unwrap_or_default();
    let mut players: Vec<_> = meta["players"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| id(&p["id"], "usr_"))
        .collect();
    players.sort();
    players.dedup();
    let status = if meta.is_object() {
        "parsed"
    } else if e.error.is_some() || e.metadata_json.is_some() {
        "error"
    } else {
        "absent"
    };
    let mut row = json!({"relative_path":rel,"bytes":e.size_bytes,"modified_ms":e.modified_at,"captured_ms":e.captured_at_ms,
        "width":e.width,"height":e.height,"world_id":id(&json!(e.world_id),"wrld_"),"world_name":e.world_name.as_deref().map(|s|s.replace('\0',"")),
        "author_id":id(&meta["author"]["id"],"usr_"),"avatar_id":id(&meta["author"]["avatarId"],"avtr_"),
        "player_ids":players,"inferred":meta["inferredFromHistory"].as_bool().unwrap_or(false),"metadata_status":status});
    row["fingerprint"] = json!(fingerprint(row.to_string()));
    row
}
fn cached(base: &Path, root: &str) -> Result<BTreeMap<String, ScreenshotLibraryEntry>> {
    let mut out = BTreeMap::new();
    for row in index_cache::entries(base, root)? {
        let Some(rel) = row
            .path
            .strip_prefix(root)
            .and_then(|p| p.strip_prefix('\\'))
        else {
            continue;
        };
        let Some((dir, name)) = rel.split_once('\\') else {
            continue;
        };
        if month(dir)
            && !name.contains(['\\', '/', ':'])
            && screenshot_image_content_type(Path::new(name)).is_some()
        {
            out.insert(format!("{dir}/{name}"), row);
        }
    }
    Ok(out)
}

#[derive(Default, Debug)]
pub struct Report {
    pub cached: usize,
    pub inspected: usize,
    pub photos: usize,
    pub parsed: usize,
    pub errors: usize,
    pub players: usize,
    pub pending: usize,
    pub written: u64,
    pub matched: usize,
}

fn months(root: &str) -> Result<Months> {
    let mut result = Months::new();
    for entry in fs::read_dir(root).map_err(|_| invalid())? {
        let entry = entry.map_err(|_| invalid())?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !month(&name) {
            continue;
        }
        // SMB can return a cached parent listing long after its children changed.
        // Query each month directly, without following junctions.
        let m = fs::symlink_metadata(entry.path()).map_err(|_| invalid())?;
        if m.is_dir() && !vrcx_0_screenshot_archive::storage::linked(&m) {
            result.insert(name, unix_time_millis(m.modified().map_err(|_| invalid())?));
        }
    }
    Ok(result)
}

fn collect(
    base: &Path,
    root: &str,
    versions: &Versions,
    folders: &Months,
    check: Option<&mut DirectoryCheck>,
    active: impl Fn() -> bool,
) -> Result<(Report, Vec<Value>)> {
    let mut cache = cached(base, root)?;
    let mut report = Report {
        cached: cache.len(),
        ..Default::default()
    };
    let mut rows = vec![];
    let mut seen = HashSet::new();
    let changed = |name: &str| {
        check
            .as_ref()
            .is_none_or(|c| c.full || c.previous.get(name) != folders.get(name))
    };
    for name in folders.keys().filter(|s| changed(s)) {
        if !active() {
            return Err(invalid());
        }
        for file in fs::read_dir(Path::new(root).join(name)).map_err(|_| invalid())? {
            let file = file.map_err(|_| invalid())?;
            let path = file.path();
            if screenshot_image_content_type(&path).is_none() {
                continue;
            }
            let m = file.metadata().map_err(|_| invalid())?;
            if !m.is_file() || vrcx_0_screenshot_archive::storage::linked(&m) || m.len() == 0 {
                continue;
            }
            let rel = format!("{name}/{}", file.file_name().to_str().ok_or_else(invalid)?);
            seen.insert(rel.clone());
            let modified = unix_time_millis(m.modified().map_err(|_| invalid())?);
            let entry = match cache
                .remove(&rel)
                .filter(|e| e.modified_at == modified && e.size_bytes == m.len() as i64)
            {
                Some(e) => e,
                None if check.is_some()
                    && versions.get(&rel).is_some_and(|(ms, bytes, _)| {
                        *ms == modified && *bytes == m.len() as i64
                    }) =>
                {
                    continue
                }
                None => {
                    report.inspected += 1;
                    let e =
                        screenshot_library_entry_from_path(root, &path, &m).ok_or_else(invalid)?;
                    let after = path.symlink_metadata().map_err(|_| invalid())?;
                    if after.len() != m.len()
                        || after.modified().ok() != m.modified().ok()
                        || vrcx_0_screenshot_archive::storage::linked(&after)
                    {
                        return Err(invalid());
                    }
                    e
                }
            };
            rows.push(record(&rel, &entry));
        }
    }
    if let Some(c) = check {
        for path in versions.keys() {
            let Some((dir, _)) = path.split_once('/') else {
                continue;
            };
            if c.full || c.previous.get(dir) != folders.get(dir) {
                if seen.contains(path) {
                    c.missing.remove(path);
                } else if folders.contains_key(dir) {
                    c.missing.insert(path.clone());
                }
            }
        }
    }
    report.photos = rows.len();
    for row in &rows {
        report.parsed += usize::from(row["metadata_status"] == "parsed");
        report.errors += usize::from(row["metadata_status"] == "error");
        report.players += row["player_ids"].as_array().map_or(0, Vec::len);
    }
    Ok((report, rows))
}
async fn publish(
    base: &Path,
    root: &str,
    b: &Binding,
    store: &DatasetStore,
    inventory: bool,
    apply: bool,
    active: impl Fn() -> bool,
) -> Result<Report> {
    let key = source(root)?;
    let mut check = if inventory {
        None
    } else {
        let Some(check) = store.begin_nas_check(&b.workspace, &key).await? else {
            return Ok(Report::default());
        };
        Some(check)
    };
    let folders = months(root)?;
    if let Some(current) = check.take() {
        if !current.full && current.previous == folders {
            if !active() || !binding(base).is_ok_and(|now| same_binding(&now, b)) {
                return Err(invalid());
            }
            current.finish(&folders).await?;
            return Ok(Report::default());
        }
        check = Some(current);
    }
    let versions = store.nas_photo_versions(&b.workspace, &key).await?;
    let (mut report, rows) = collect(base, root, &versions, &folders, check.as_mut(), &active)?;
    let mut pending = Vec::new();
    for row in &rows {
        let rel = row["relative_path"].as_str().ok_or_else(invalid)?;
        match versions.get(rel) {
            Some((_, _, hash)) if row["fingerprint"] == *hash => report.matched += 1,
            Some((modified, _, _))
                if *modified > row["modified_ms"].as_i64().ok_or_else(invalid)? => {}
            _ => pending.push(row.clone()),
        }
    }
    report.pending = pending.len();
    if apply && !pending.is_empty() {
        report.written = store
            .write_nas_photos(&b.workspace, &key, &pending, inventory, || {
                active() && binding(base).is_ok_and(|now| same_binding(&now, b))
            })
            .await?;
        let after = store.nas_photo_versions(&b.workspace, &key).await?;
        if !inventory
            && pending.iter().any(|r| {
                !after
                    .get(r["relative_path"].as_str().unwrap_or_default())
                    .is_some_and(|(_, _, h)| r["fingerprint"] == *h)
            })
        {
            return Err(invalid());
        }
        report.matched = rows
            .iter()
            .filter(|r| {
                after
                    .get(r["relative_path"].as_str().unwrap_or_default())
                    .is_some_and(|(_, _, h)| r["fingerprint"] == *h)
            })
            .count();
    }
    if let Some(check) = check {
        if !active() || !binding(base).is_ok_and(|now| same_binding(&now, b)) {
            return Err(invalid());
        }
        check.finish(&folders).await?;
    }
    Ok(report)
}

fn same_binding(now: &Binding, previous: &Binding) -> bool {
    !now.paused
        && now.workspace == previous.workspace
        && now.profile_id == previous.profile_id
        && now.connection == previous.connection
}

pub async fn index_existing(
    base: &Path,
    root: &str,
    workspace: &str,
    apply: bool,
) -> Result<Report> {
    let b = binding(base)?;
    if b.workspace != workspace {
        return Err(invalid());
    }
    let params = open_connection_parameters(&b.connection).ok_or_else(invalid)?;
    let input = serde_json::from_str(&params).map_err(|_| invalid())?;
    let remote = Remote::new(&input)?;
    let store = remote.backend.screenshot_store().ok_or_else(invalid)?;
    publish(base, root, &b, &store, true, apply, || true).await
}

pub(super) struct Checkpoint {
    workspace: String,
    profile: String,
    source: String,
    revision: Revision,
}

impl DatasetSyncRuntime {
    pub(crate) fn invalidate_photo_checkpoint(&self) {
        *self
            .photo_checkpoint
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub async fn nas_photo_status(
        &self,
        screenshots: &crate::DesktopScreenshotRuntime,
    ) -> Result<super::ArchiveStatus> {
        let root = screenshots.directories().archive_root();
        let key = source(root)?;
        let (_, b, r) = self.active()?;
        let count = if b.paused {
            0
        } else {
            self.check_profile(&b).await?;
            r.backend
                .screenshot_store()
                .ok_or_else(invalid)?
                .nas_photo_count(&b.workspace, &key)
                .await?
        };
        Ok(super::ArchiveStatus {
            workspace: b.workspace,
            root: Some(root.into()),
            in_place: Some(true),
            verified: count.try_into().map_err(|_| invalid())?,
            players: true,
            room: false,
            failure: None,
        })
    }

    pub async fn nas_photo_tick(
        &self,
        screenshots: &crate::DesktopScreenshotRuntime,
        active: impl Fn() -> bool,
    ) -> Result<Report> {
        let dirs = screenshots.directories();
        let root = dirs.archive_root();
        let local = dirs.indexed_nas().map(|_| dirs.primary());
        let result = if local.is_some() {
            Ok(Report::default())
        } else {
            self.tick_existing_root(root, &active).await
        };
        // A reader may have no permission to publish or no live SMB connection.
        // Still retrieve the last committed snapshot from another device.
        if active() && !screenshots.scan_status().running {
            if let Some(status) = self
                .merge_photo_snapshot(root, local, screenshots.index_cache(), true, active)
                .await?
            {
                if status.changed > 0 || status.deleted > 0 {
                    screenshots.notify_index_refresh(status);
                }
            }
        }
        result
    }

    pub(super) async fn tick_existing_root(
        &self,
        root: &str,
        active: impl Fn() -> bool,
    ) -> Result<Report> {
        if source(root).is_err() || !self.has_connection() {
            return Ok(Report::default());
        }
        let (_, b, r) = self.active()?;
        if b.paused || !active() {
            return Ok(Report::default());
        }
        self.check_profile(&b).await?;
        let store = r.backend.screenshot_store().ok_or_else(invalid)?;
        publish(&self.app_data, root, &b, &store, false, true, active).await
    }
}

#[cfg(test)]
mod tests;
