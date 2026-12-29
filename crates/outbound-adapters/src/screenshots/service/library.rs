use super::directories::ScreenshotDirectories;
use super::metadata::is_screenshot_content_asset_path;
use super::paths::{now_rfc3339, option_string, path_string, unix_time_millis};
use super::thumbnail::{
    delete_stale_thumbnail_cache_for_source, delete_thumbnail_cache_for_source_paths,
    ensure_screenshot_thumbnail_in_root, prewarm_screenshot_thumbnails,
};
use super::{
    get_screenshot_metadata, read_image_dimensions, screenshot_image_content_type, HashSet,
    MetadataCacheDb, Path, PathBuf, PngDimensions, Result, ScreenshotFolderTree,
    ScreenshotLibraryEntry, ScreenshotLibraryImage, ScreenshotLibraryScanStatus,
    ScreenshotTimeWindow, ScreenshotWindowImages, SCREENSHOT_LIBRARY_INDEX_VERSION,
};
use vrcx_0_application::media::ScreenshotFavorites;
use vrcx_0_application_core::{RuntimeEventBus, TaskStopToken, TaskSupervisor};

pub fn screenshot_library_entry_from_path(
    scan_root: &str,
    path: &Path,
    metadata: &std::fs::Metadata,
) -> Option<ScreenshotLibraryEntry> {
    let path_value = path_string(path);
    let folder_path = path.parent().map(path_string).unwrap_or_default();
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let modified_at = metadata
        .modified()
        .map(unix_time_millis)
        .unwrap_or_default();
    let created_at = metadata.created().ok().map(unix_time_millis);
    let PngDimensions { width, height } = read_image_dimensions(path);
    let screenshot_metadata = get_screenshot_metadata(&path_value);
    // The directory listing may outlive a network connection. Mark the scan
    // incomplete if the photo disappeared before we could read either field.
    if screenshot_metadata.is_none() && width.is_none() && height.is_none() {
        return None;
    }
    let error = screenshot_metadata
        .as_ref()
        .and_then(|metadata| metadata.error.clone());
    let metadata_json = screenshot_metadata
        .as_ref()
        .filter(|metadata| metadata.error.is_none())
        .and_then(|metadata| serde_json::to_string(metadata).ok());
    let (world_id, world_name, captured_at) = screenshot_metadata
        .as_ref()
        .filter(|metadata| metadata.error.is_none())
        .map(|metadata| {
            (
                option_string(&metadata.world.id),
                metadata
                    .world
                    .name
                    .clone()
                    .filter(|value| !value.is_empty()),
                metadata.timestamp.clone().filter(|value| !value.is_empty()),
            )
        })
        .unwrap_or_default();
    let captured_at_ms = vrcx_0_core::screenshots::screenshot_captured_at_ms(
        captured_at.as_deref(),
        &file_name,
        modified_at,
    );

    Some(ScreenshotLibraryEntry {
        scan_root: scan_root.to_string(),
        path: path_value,
        folder_path,
        file_name,
        size_bytes: metadata.len() as i64,
        modified_at,
        created_at,
        width,
        height,
        world_id,
        world_name,
        captured_at,
        captured_at_ms,
        metadata_json,
        error,
    })
}

pub fn index_new_screenshot(root: &str, cache: &MetadataCacheDb, path: &Path) -> Result<()> {
    if root.is_empty()
        || !super::paths::is_vrchat_screenshot_path(path)
        || !vrcx_0_platform::path_utils::is_path_inside_directory(path, Path::new(root))
    {
        return Ok(());
    }
    let _index = cache.lock_library_index();
    let metadata = std::fs::metadata(path)?;
    let Some(entry) = screenshot_library_entry_from_path(root, path, &metadata) else {
        return Err(crate::Error::Custom(
            "new screenshot could not be read for indexing".into(),
        ));
    };
    cache.replace_library_entries(root, &HashSet::new(), &[entry], false)?;
    Ok(())
}

// A read-only archive can also be an external screenshot directory. Its
// generated previews must not appear as standalone photos or favorites.
fn archive_preview(path: &Path) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .and_then(|name| name.strip_suffix(".v1.webp"))
        .is_some_and(|sha| sha.len() == 64 && sha.bytes().all(|b| b.is_ascii_hexdigit()))
        && path
            .parent()
            .is_some_and(|dir| dir.join(".sakura-screenshots-v1").is_file())
}

pub(super) fn scan_screenshot_library_in(
    root: &Path,
    cache: &MetadataCacheDb,
    thumbnail_cache_dir: Option<&Path>,
    force: bool,
    stop_token: Option<&TaskStopToken>,
    precache: bool,
    external_directories: Option<&ScreenshotDirectories>,
) -> ScreenshotLibraryScanStatus {
    let mut status = ScreenshotLibraryScanStatus {
        running: true,
        ..Default::default()
    };

    if !root.is_dir() {
        status.running = false;
        status.error = Some("Screenshot folder does not exist.".into());
        status.last_scan_at = Some(now_rfc3339());
        return status;
    }

    let _index = cache.lock_library_index();
    let root_string = path_string(root);
    let existing = cache.library_file_states(&root_string);
    let thumbnails = thumbnail_cache_dir
        .filter(|_| precache)
        .map(|directory| (directory, cache.indexed_thumbnail_sources(&root_string)));
    let removed = || {
        external_directories.is_some_and(|directories| {
            directories
                .with_external_root(&root_string, || ())
                .is_none()
        })
    };
    let mut seen = HashSet::new();
    let mut changed_entries = Vec::new();
    let mut traversal_error_count = 0usize;
    let mut file_error_count = 0usize;
    let mut thumbnail_error_count = 0usize;

    for entry in walkdir::WalkDir::new(root) {
        if removed() {
            status.running = false;
            status.last_scan_at = Some(now_rfc3339());
            return status;
        }
        if stop_token.is_some_and(TaskStopToken::is_stop_requested) {
            status.running = false;
            status.error = Some("Screenshot library scan was stopped.".into());
            status.last_scan_at = Some(now_rfc3339());
            return status;
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(_) => {
                traversal_error_count += 1;
                continue;
            }
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if screenshot_image_content_type(path).is_none()
            || archive_preview(path)
            || (!precache && is_screenshot_content_asset_path(path))
        {
            continue;
        }

        status.scanned += 1;
        let path_value = path_string(path);
        seen.insert(path_value.clone());
        // WalkDir already has the directory enumeration metadata on Windows.
        let Ok(metadata) = entry.metadata() else {
            file_error_count += 1;
            continue;
        };
        let size_bytes = metadata.len() as i64;
        let modified_at = metadata
            .modified()
            .map(unix_time_millis)
            .unwrap_or_default();

        let cached = existing.get(&path_value);
        let same_file = cached.is_some_and(|cached| {
            cached.size_bytes == size_bytes && cached.modified_at == modified_at
        });
        if let Some((cache_dir, _)) = thumbnails
            .as_ref()
            .filter(|(_, sources)| !same_file || !sources.contains(&path_value))
        {
            if let Err(error) =
                ensure_screenshot_thumbnail_in_root(&path_value, cache_dir, cache, root)
            {
                thumbnail_error_count += 1;
                tracing::debug!(path = %path.display(), %error, "failed to cache external screenshot thumbnail");
            }
        }

        if !force
            && same_file
            && cached.is_some_and(|cached| cached.index_version >= SCREENSHOT_LIBRARY_INDEX_VERSION)
        {
            status.skipped += 1;
            continue;
        }

        if let Some(library_entry) =
            screenshot_library_entry_from_path(&root_string, path, &metadata)
        {
            changed_entries.push(library_entry);
            status.changed += 1;
        } else {
            file_error_count += 1;
        }
    }

    let prune_missing = traversal_error_count == 0
        && file_error_count == 0
        && (!precache || std::fs::read_dir(root).is_ok());
    let deleted_source_paths = if prune_missing {
        existing
            .keys()
            .filter(|path| !seen.contains(*path))
            .cloned()
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let mut errors = Vec::new();
    let replace =
        || cache.replace_library_entries(&root_string, &seen, &changed_entries, prune_missing);
    let result = match external_directories {
        // Hold the directory lock through the write so Remove and index replacement cannot race.
        Some(directories) => directories.with_external_root(&root_string, replace),
        None => Some(replace()),
    };
    match result {
        Some(Ok(deleted)) => {
            status.indexed = u32::try_from(changed_entries.len()).unwrap_or(u32::MAX);
            status.deleted = u32::try_from(deleted).unwrap_or(u32::MAX);
            if let Some(cache_dir) = thumbnail_cache_dir {
                for entry in &changed_entries {
                    if existing.get(&entry.path).is_some_and(|old| {
                        old.size_bytes != entry.size_bytes || old.modified_at != entry.modified_at
                    }) {
                        delete_stale_thumbnail_cache_for_source(
                            cache_dir,
                            cache,
                            &entry.path,
                            entry.size_bytes,
                            entry.modified_at,
                        );
                    }
                }
                if deleted > 0 {
                    delete_thumbnail_cache_for_source_paths(
                        cache_dir,
                        cache,
                        &deleted_source_paths,
                    );
                }
            }
        }
        Some(Err(error)) => errors.push(error.to_string()),
        None => {}
    }
    if traversal_error_count > 0 {
        errors.push(format!(
            "Failed to read {traversal_error_count} screenshot entries; skipped pruning missing files."
        ));
    }
    if file_error_count > 0 {
        errors.push(format!(
            "Failed to read {file_error_count} screenshot files; skipped pruning missing files."
        ));
    }
    if thumbnail_error_count > 0 {
        errors.push(format!(
            "Could not create {thumbnail_error_count} screenshot thumbnails."
        ));
    }
    if !errors.is_empty() {
        status.error = Some(errors.join(" "));
    }
    status.running = false;
    status.last_scan_at = Some(now_rfc3339());
    status
}

pub enum PrimaryScan {
    Files { force: bool },
    Indexed(ScreenshotLibraryScanStatus),
    ExternalOnly,
}

pub fn start_screenshot_library_scan<F>(
    cache: &MetadataCacheDb,
    favorites: ScreenshotFavorites,
    thumbnail_cache_dir: PathBuf,
    event_bus: RuntimeEventBus,
    tasks: TaskSupervisor,
    directories: ScreenshotDirectories,
    primary_scan: impl FnOnce(TaskStopToken) -> F + Send + 'static,
) -> ScreenshotLibraryScanStatus
where
    F: std::future::Future<Output = PrimaryScan> + Send + 'static,
{
    let roots = directories.paths();
    if roots.iter().all(String::is_empty) {
        let status = ScreenshotLibraryScanStatus {
            running: false,
            error: Some("VRChat photos folder is not configured.".into()),
            last_scan_at: Some(now_rfc3339()),
            ..Default::default()
        };
        cache.set_scan_status(status.clone());
        event_bus.emit(status.clone());
        return status;
    }

    if !cache.try_begin_scan() {
        return cache.scan_status();
    }

    let cache_for_scan = cache.clone();
    let started = ScreenshotLibraryScanStatus {
        running: true,
        ..Default::default()
    };
    cache.set_scan_status(started.clone());
    event_bus.emit(started);
    let failure_cache = cache.clone();
    let failure_bus = event_bus.clone();
    let run = move |stop_token: TaskStopToken| {
        let primary = tokio::runtime::Handle::current().block_on(primary_scan(stop_token.clone()));
        let (indexed, force, mut status) = match primary {
            PrimaryScan::Files { force } => (false, force, ScreenshotLibraryScanStatus::default()),
            PrimaryScan::Indexed(status) => (true, false, status),
            PrimaryScan::ExternalOnly => (true, false, ScreenshotLibraryScanStatus::default()),
        };
        let mut errors = status.error.take().into_iter().collect::<Vec<_>>();
        for (index, root) in roots.iter().enumerate() {
            if directories.indexed_nas() == Some(root.as_str())
                || (index == 0 && indexed)
                || root.is_empty()
                || (index > 0
                    && (directories.with_external_root(root, || ()).is_none()
                        || std::fs::read_dir(root).is_err()))
            {
                continue;
            }
            if stop_token.is_stop_requested() {
                break;
            }
            let scan = scan_screenshot_library_in(
                Path::new(root),
                &cache_for_scan,
                Some(&thumbnail_cache_dir),
                force,
                Some(&stop_token),
                index > 0,
                (index > 0).then_some(&directories),
            );
            status.scanned = status.scanned.saturating_add(scan.scanned);
            status.indexed = status.indexed.saturating_add(scan.indexed);
            status.changed = status.changed.saturating_add(scan.changed);
            status.skipped = status.skipped.saturating_add(scan.skipped);
            status.deleted = status.deleted.saturating_add(scan.deleted);
            if let Some(error) = scan.error {
                if index == 0 {
                    errors.push(error);
                } else {
                    errors.push(format!("{root}: {error}"));
                }
            }
        }
        if !stop_token.is_stop_requested() {
            if let Err(error) = favorites.relink_missing(&directories.paths()) {
                tracing::warn!(%error, "failed to relink missing screenshot favorites");
            }
        }

        status.last_scan_at = Some(now_rfc3339());
        status.error = (!errors.is_empty()).then(|| errors.join(" "));
        cache_for_scan.finish_scan(status.clone());
        event_bus.emit(status);

        // Warm the primary directory only after the scan reports finished, so
        // the gallery is usable immediately and thumbnails fill in behind it.
        let primary = directories.primary().to_owned();
        if !indexed
            && !primary.is_empty()
            && !primary.starts_with(r"\\")
            && !stop_token.is_stop_requested()
        {
            let generated = prewarm_screenshot_thumbnails_for_root(
                &cache_for_scan,
                &thumbnail_cache_dir,
                &primary,
                &stop_token,
            );
            tracing::debug!(generated, "prewarmed screenshot thumbnails");
        }
    };
    tasks.spawn_cancellable(move |stop_token| async move {
        if let Err(error) = tokio::task::spawn_blocking(move || run(stop_token)).await {
            tracing::error!(%error, "screenshot scan task failed");
            let status = ScreenshotLibraryScanStatus {
                error: Some("Screenshot scan task failed.".into()),
                last_scan_at: Some(now_rfc3339()),
                ..Default::default()
            };
            failure_cache.finish_scan(status.clone());
            failure_bus.emit(status);
        }
    });

    cache.scan_status()
}

/// Warms grid thumbnails for an already-indexed root. The primary directory is
/// scanned without generating thumbnails, so this fills the cache in the
/// background instead of making the gallery decode on demand while scrolling.
pub fn prewarm_screenshot_thumbnails_for_root(
    cache: &MetadataCacheDb,
    thumbnail_cache_dir: &Path,
    root: &str,
    stop_token: &TaskStopToken,
) -> usize {
    if root.is_empty() || !Path::new(root).is_dir() {
        return 0;
    }
    let entries: Vec<(String, i64, i64)> = cache
        .library_file_states(root)
        .into_iter()
        .map(|(path, state)| (path, state.size_bytes, state.modified_at))
        .collect();
    prewarm_screenshot_thumbnails(
        &entries,
        thumbnail_cache_dir,
        cache,
        Path::new(root),
        &|| stop_token.is_stop_requested(),
    )
}

pub fn screenshot_folder_tree(
    cache: &MetadataCacheDb,
    root_path: &str,
) -> Result<ScreenshotFolderTree> {
    Ok(cache.screenshot_folder_tree_for_root(root_path)?)
}

pub fn list_screenshot_folder_images(
    cache: &MetadataCacheDb,
    folder_path: &str,
    root_path: &str,
) -> Result<Vec<ScreenshotLibraryImage>> {
    Ok(cache.list_screenshot_folder_images_for_root(root_path, folder_path)?)
}

pub fn random_screenshot_path_in_folder_tree(
    cache: &MetadataCacheDb,
    folder_path: &str,
    root_path: &str,
) -> Result<Option<String>> {
    Ok(cache.random_screenshot_path_in_folder_tree_for_root(root_path, folder_path)?)
}

pub fn list_world_screenshots(
    cache: &MetadataCacheDb,
    world_id: &str,
    root_paths: &[String],
) -> Result<Vec<ScreenshotLibraryImage>> {
    Ok(cache.list_world_screenshots_for_roots(root_paths, world_id)?)
}

pub fn list_screenshots_in_windows(
    cache: &MetadataCacheDb,
    windows: &[ScreenshotTimeWindow],
    limit_per_window: i64,
    vrchat_only: bool,
    root_paths: &[String],
    author_id: &str,
) -> Result<Vec<ScreenshotWindowImages>> {
    Ok(cache.list_screenshots_in_windows_for_roots(
        root_paths,
        windows,
        limit_per_window,
        vrchat_only,
        author_id,
    )?)
}

pub fn top_screenshot_world(
    cache: &MetadataCacheDb,
    window: ScreenshotTimeWindow,
    root_paths: &[String],
    author_id: &str,
) -> Result<Option<vrcx_0_core::screenshots::ScreenshotWorldCount>> {
    Ok(cache.top_screenshot_world_for_roots(root_paths, window, author_id)?)
}

pub fn forget_screenshot_root(
    cache: &MetadataCacheDb,
    thumbnail_cache_dir: &Path,
    root: &str,
) -> Result<()> {
    let paths: Vec<_> = cache.library_file_states(root).into_keys().collect();
    cache.replace_library_entries(root, &HashSet::new(), &[], true)?;
    delete_thumbnail_cache_for_source_paths(thumbnail_cache_dir, cache, &paths);
    Ok(())
}

pub fn forget_screenshot_file(
    cache: &MetadataCacheDb,
    thumbnail_cache_dir: &Path,
    path: &str,
) -> Result<()> {
    cache.delete_screenshot_entry(path)?;
    delete_thumbnail_cache_for_source_paths(thumbnail_cache_dir, cache, &[path.to_owned()]);
    Ok(())
}
