use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::SystemTime;

use serde::Serialize;

use crate::vrchat_paths;
pub use vrcx_0_asset_cache::{asset_id, asset_version};
pub use vrcx_0_asset_cache::{
    catalog::CacheSnapshot,
    cleanup::{CacheCleanupItem, CacheCleanupStatus},
    downloads::GameDownload,
};
use vrcx_0_asset_cache::{catalog::CacheStore, cleanup, downloads, scan};

pub fn recent_downloads() -> std::io::Result<Vec<GameDownload>> {
    downloads::recent(&vrchat_paths::vrchat_app_data())
}

// Salted per process. A config change between preview and confirmation must
// never redirect a cleanup to a different root, even with identical entries.
fn root_token(root: &Path) -> std::io::Result<String> {
    static SALT: OnceLock<RandomState> = OnceLock::new();
    let identity = (fs::canonicalize(root)?, fs::metadata(root)?.created().ok());
    Ok(format!(
        "{:016x}",
        SALT.get_or_init(RandomState::new).hash_one(identity)
    ))
}

// A mapped share must not bypass the storage-side cleanup switch. Unknown
// volume types remain usable for read-only scans and identification.
#[cfg(windows)]
fn local_volume(canonical: &Path) -> bool {
    use std::path::{Component, Prefix};
    use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
    let Some(Component::Prefix(prefix)) = canonical.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return false;
    };
    let drive = [letter as u16, b':' as u16, b'\\' as u16, 0];
    // SAFETY: drive is a valid nul-terminated drive root for the duration of this call.
    let kind = unsafe { GetDriveTypeW(drive.as_ptr()) };
    matches!(kind, 2 | 3 | 6) // DRIVE_REMOVABLE, DRIVE_FIXED, DRIVE_RAMDISK
}

#[cfg(target_os = "linux")]
fn local_volume(canonical: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = fs::metadata(canonical) else {
        return false;
    };
    let device = format!("{}:{}", libc::major(meta.dev()), libc::minor(meta.dev()));
    fs::read_to_string("/proc/self/mountinfo").is_ok_and(|mounts| {
        mounts.lines().any(|line| {
            line.split_ascii_whitespace().nth(2) == Some(device.as_str())
                && line.split_once(" - ").is_some_and(|(_, rest)| {
                    matches!(
                        rest.split_ascii_whitespace().next(),
                        Some(
                            "ext2"
                                | "ext3"
                                | "ext4"
                                | "btrfs"
                                | "xfs"
                                | "f2fs"
                                | "zfs"
                                | "vfat"
                                | "exfat"
                                | "ntfs"
                                | "ntfs3"
                                | "tmpfs"
                        )
                    )
                })
        })
    })
}

#[cfg(not(any(windows, target_os = "linux")))]
fn local_volume(_: &Path) -> bool {
    false
}

fn allow_local_cleanup(root: &Path) -> bool {
    fs::canonicalize(root).is_ok_and(|canonical| local_volume(&canonical))
}

pub fn scan_inventory() -> std::io::Result<CacheSnapshot> {
    let root = configured_root()?;
    let token = root_token(&root)?;
    let inventory = scan::scan_mounted(&root)?;
    if root_token(&root)? != token {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(CacheSnapshot {
        store: CacheStore {
            id: "@local".into(),
            label: String::new(),
            scanned_at: chrono::Utc::now().timestamp(),
            online: true,
        },
        inventory,
        mappings: Vec::new(),
        cleanup_token: allow_local_cleanup(&root).then(|| token.clone()),
        local_root: Some(token),
    })
}

pub use vrcx_0_asset_cache::{catalog::WorldMapping, scan::Entry};

pub fn stage_world(token: &str, key: &WorldMapping, entry: &Entry) -> std::io::Result<String> {
    use std::sync::Mutex;
    static STAGING: Mutex<()> = Mutex::new(());
    let _guard = STAGING
        .try_lock()
        .map_err(|_| std::io::Error::other("World staging busy"))?;
    let root = configured_root()?;
    let invalid = || std::io::Error::other("Refresh the local world cache and check the version");
    if !key.valid()
        || !matches!(chrono::Utc::now().timestamp() - key.checked_at, 0..=120)
        || !allow_local_cleanup(&root)
        || root_token(&root)? != token
    {
        return Err(invalid());
    }
    if entry.directory != key.directory || entry.version != key.version {
        return Err(invalid());
    }
    // The staging operation re-reads this exact entry and compares it with the preview.
    let temp = vrcx_0_asset_cache::stage::stage(&root, entry)?;
    if root_token(&configured_root()?)? != token {
        return Err(invalid());
    }
    let path = temp.path().to_str().ok_or_else(invalid)?.to_owned();
    let _ = temp.keep();
    Ok(path)
}

pub fn clean_old_versions(
    token: &str,
    items: &[CacheCleanupItem],
) -> std::io::Result<Vec<CacheCleanupStatus>> {
    let root = configured_root()?;
    if !allow_local_cleanup(&root) || root_token(&root)? != token {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    cleanup::clean_versions(&root, items)
}

// A temporarily unreachable custom folder must never target another local cache.
fn configured_root() -> std::io::Result<PathBuf> {
    configured_root_in(&vrchat_paths::vrchat_app_data())
}

fn configured_root_in(app_data: &Path) -> std::io::Result<PathBuf> {
    if !app_data.is_absolute() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let mut root = app_data.to_path_buf();
    match fs::read(app_data.join("config.json")) {
        Ok(config) => {
            let json: serde_json::Value = serde_json::from_slice(
                config.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&config),
            )?;
            match json.get("cache_directory") {
                Some(serde_json::Value::String(path)) if !path.is_empty() => {
                    root = PathBuf::from(path)
                }
                Some(serde_json::Value::String(_) | serde_json::Value::Null) | None => {}
                _ => return Err(std::io::ErrorKind::InvalidData.into()),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    if !root.is_absolute() {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    Ok(root.join("Cache-WindowsPlayer"))
}

#[derive(Serialize, specta::Type)]
pub struct CacheCheckResult {
    #[serde(rename = "Item1")]
    item1: i64,
    #[serde(rename = "Item2")]
    item2: bool,
    #[serde(rename = "Item3")]
    item3: String,
}

pub fn get_vrchat_cache_full_location(
    file_id: &str,
    file_version: i32,
    variant: &str,
    variant_version: i32,
) -> String {
    let Ok(cache_path) = configured_root() else {
        return String::new();
    };
    get_vrchat_cache_full_location_in(&cache_path, file_id, file_version, variant, variant_version)
}

fn get_vrchat_cache_full_location_in(
    cache_path: &Path,
    file_id: &str,
    file_version: i32,
    variant: &str,
    variant_version: i32,
) -> String {
    cache_path
        .join(asset_id(file_id, variant))
        .join(asset_version(file_version, variant_version))
        .to_string_lossy()
        .into_owned()
}

pub fn check_vrchat_cache(
    file_id: &str,
    file_version: i32,
    variant: &str,
    variant_version: i32,
) -> CacheCheckResult {
    let Ok(cache_path) = configured_root() else {
        return CacheCheckResult {
            item1: -1,
            item2: false,
            item3: String::new(),
        };
    };
    check_vrchat_cache_in(&cache_path, file_id, file_version, variant, variant_version)
}

fn check_vrchat_cache_in(
    cache_path: &Path,
    file_id: &str,
    file_version: i32,
    variant: &str,
    variant_version: i32,
) -> CacheCheckResult {
    let mut file_size = -1i64;
    let mut is_locked = false;

    let mut full_location = get_vrchat_cache_full_location_in(
        cache_path,
        file_id,
        file_version,
        variant,
        variant_version,
    );
    // Only unversioned legacy requests can fall back to an older package layout.
    // A known security version must match all 128 bits, including the first word.
    if variant_version == 0 && !Path::new(&full_location).is_dir() {
        let plain = get_vrchat_cache_full_location_in(cache_path, file_id, file_version, "", 0);
        if Path::new(&plain).is_dir() {
            full_location = plain;
        } else if let Some(found) = unique_legacy_entry(cache_path, file_id, file_version, variant)
        {
            full_location = found.to_string_lossy().into_owned();
        }
    }

    let file_location = PathBuf::from(&full_location).join("__data");
    let mut cache_path = String::new();
    if file_location.exists() {
        cache_path = full_location.clone();
        if let Ok(meta) = fs::metadata(&file_location) {
            file_size = meta.len() as i64;
        }
    }
    if PathBuf::from(&full_location).join("__lock").exists() {
        is_locked = true;
    }

    CacheCheckResult {
        item1: file_size,
        item2: is_locked,
        item3: cache_path,
    }
}

pub fn delete_cache(
    file_id: &str,
    file_version: i32,
    variant: &str,
    variant_version: i32,
) -> std::io::Result<()> {
    let cache_path = configured_root()?;
    delete_cache_in(&cache_path, file_id, file_version, variant, variant_version)
}

fn delete_cache_in(
    cache_path: &Path,
    file_id: &str,
    file_version: i32,
    variant: &str,
    variant_version: i32,
) -> std::io::Result<()> {
    let requested = cache_path
        .join(asset_id(file_id, variant))
        .join(asset_version(file_version, variant_version));
    let plain = cache_path
        .join(asset_id(file_id, ""))
        .join(asset_version(file_version, 0));
    if variant_version != 0 && !requested.try_exists()? {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let mut paths = vec![requested];
    if paths[0] != plain {
        paths.push(plain);
    }
    for path in &paths {
        if path.join("__lock").try_exists()? {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
    }
    for path in paths {
        if path.try_exists()? {
            if path.join("__lock").try_exists()? {
                return Err(std::io::ErrorKind::WouldBlock.into());
            }
            fs::remove_dir_all(path)?;
        }
    }
    Ok(())
}

pub fn delete_all_cache() -> std::io::Result<()> {
    let cache_path = PathBuf::from(vrchat_paths::vrchat_cache_location());
    delete_all_cache_in(&cache_path)
}

fn delete_all_cache_in(cache_path: &Path) -> std::io::Result<()> {
    if cache_path.exists() {
        delete_cache_root(cache_path)?;
        fs::create_dir_all(cache_path)?;
    }
    Ok(())
}

pub fn delete_cache_root(cache_path: &Path) -> std::io::Result<()> {
    if cache_path.exists() {
        fs::remove_dir_all(cache_path)?;
    }
    Ok(())
}

pub fn sweep_cache() -> Vec<String> {
    let cache_path = PathBuf::from(vrchat_paths::vrchat_cache_location());
    sweep_cache_in(&cache_path, None)
}

pub fn sweep_cache_to_size(max_size_bytes: i64) -> Vec<String> {
    let cache_path = PathBuf::from(vrchat_paths::vrchat_cache_location());
    sweep_cache_in(&cache_path, Some(max_size_bytes))
}

fn sweep_cache_in(cache_path: &Path, max_size_bytes: Option<i64>) -> Vec<String> {
    let mut output = Vec::new();

    if !cache_path.exists() {
        return output;
    }

    let Ok(entries) = fs::read_dir(cache_path) else {
        return output;
    };

    for entry in entries.flatten() {
        let cache_dir = entry.path();
        if !cache_dir.is_dir() {
            continue;
        }

        let Ok(version_entries) = fs::read_dir(&cache_dir) else {
            continue;
        };

        let mut version_dirs: Vec<PathBuf> = version_entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();

        version_dirs.retain(|version_dir| {
            let Ok(mut children) = fs::read_dir(version_dir) else {
                return true;
            };
            if children.next().is_some() {
                return true;
            }
            let _ = fs::remove_dir(version_dir);
            false
        });

        version_dirs.sort_by_key(|p| {
            fs::metadata(p)
                .and_then(|m| m.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
        });

        for index in 0..version_dirs.len() {
            let version_dir = &version_dirs[index];
            if index == version_dirs.len() - 1 {
                continue;
            }

            if version_dir.join("__lock").exists() {
                continue;
            }

            let rel = cache_relative_path(&cache_dir, version_dir);
            if fs::remove_dir_all(version_dir).is_ok() {
                output.push(rel);
            }
        }

        let is_empty = fs::read_dir(&cache_dir)
            .ok()
            .and_then(|mut it| it.next())
            .is_none();
        if is_empty {
            let _ = fs::remove_dir(&cache_dir);
        }
    }

    if let Some(max_size_bytes) = max_size_bytes {
        trim_cache_to_size(cache_path, max_size_bytes, &mut output);
    }
    output
}

struct CacheTrimCandidate {
    path: PathBuf,
    relative_path: String,
    modified: SystemTime,
    size: i64,
}

fn trim_cache_to_size(cache_path: &Path, max_size_bytes: i64, output: &mut Vec<String>) {
    let mut total_size = cache_size_in(cache_path);
    if max_size_bytes < 0 || total_size <= max_size_bytes {
        return;
    }

    let Ok(cache_dirs) = fs::read_dir(cache_path) else {
        return;
    };
    let mut candidates = Vec::new();
    for cache_dir in cache_dirs.flatten().map(|entry| entry.path()) {
        let Ok(version_dirs) = fs::read_dir(&cache_dir) else {
            continue;
        };
        for version_dir in version_dirs.flatten().map(|entry| entry.path()) {
            if !version_dir.is_dir() || version_dir.join("__lock").exists() {
                continue;
            }
            let modified = fs::metadata(version_dir.join("__data"))
                .or_else(|_| fs::metadata(&version_dir))
                .and_then(|metadata| metadata.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            candidates.push(CacheTrimCandidate {
                relative_path: cache_relative_path(&cache_dir, &version_dir),
                size: dir_size(&version_dir),
                path: version_dir,
                modified,
            });
        }
    }
    candidates.sort_by(|left, right| {
        left.modified
            .cmp(&right.modified)
            .then_with(|| left.relative_path.cmp(&right.relative_path))
    });

    for candidate in candidates {
        if total_size <= max_size_bytes {
            break;
        }
        if remove_trim_candidate(&candidate.path) {
            total_size = total_size.saturating_sub(candidate.size);
            output.push(candidate.relative_path);
            if let Some(cache_dir) = candidate.path.parent() {
                let is_empty = fs::read_dir(cache_dir)
                    .ok()
                    .and_then(|mut entries| entries.next())
                    .is_none();
                if is_empty {
                    let _ = fs::remove_dir(cache_dir);
                }
            }
        }
    }
}

fn remove_trim_candidate(path: &Path) -> bool {
    !path.join("__lock").exists() && fs::remove_dir_all(path).is_ok()
}

fn cache_relative_path(cache_dir: &Path, version_dir: &Path) -> String {
    format!(
        "{}\\{}",
        cache_dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default(),
        version_dir
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    )
}

pub fn cache_size() -> i64 {
    let cache_path = PathBuf::from(vrchat_paths::vrchat_cache_location());
    cache_size_in(&cache_path)
}

fn cache_size_in(cache_path: &Path) -> i64 {
    if !cache_path.exists() {
        return 0;
    }
    dir_size(cache_path)
}

/// Some older API responses and avatars omit a version token. Only show an
/// unambiguous local file. Never use this approximate lookup for deletion.
fn unique_legacy_entry(root: &Path, file: &str, version: i32, variant: &str) -> Option<PathBuf> {
    let suffix = asset_version(version, 0);
    let mut candidates = fs::read_dir(root.join(asset_id(file, variant)))
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            name.len() == 32
                && name.bytes().all(|b| b.is_ascii_hexdigit())
                && name.ends_with(&suffix[16..])
        });
    let first = candidates.next()?;
    candidates.next().is_none().then(|| first.path())
}

fn dir_size(path: &Path) -> i64 {
    walkdir::WalkDir::new(path)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len() as i64)
        .sum()
}

#[cfg(test)]
mod tests;
