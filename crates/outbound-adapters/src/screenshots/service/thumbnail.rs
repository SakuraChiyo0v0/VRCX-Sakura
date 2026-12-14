use std::sync::{atomic::Ordering, Mutex};

use vrcx_0_core::time::now_unix_seconds;
use vrcx_0_media::screenshot_thumbnail::{
    encode_screenshot_detail_preview_webp, encode_screenshot_preview_webp,
    encode_screenshot_thumbnail_webp, screenshot_detail_preview_cache_key,
    screenshot_preview_cache_key, screenshot_thumbnail_cache_key, screenshot_thumbnail_files,
    screenshot_thumbnail_source_state,
    validate_screenshot_thumbnail_source as validate_thumbnail_media_source,
    write_thumbnail_atomically, ScreenshotThumbnailFile,
};

use super::paths::{
    path_string, SCREENSHOT_DETAIL_HARD_LIMIT_BYTES, SCREENSHOT_DETAIL_TARGET_BYTES,
    SCREENSHOT_THUMBNAIL_CLEANUP_INTERVAL_SECONDS, SCREENSHOT_THUMBNAIL_HARD_LIMIT_BYTES,
    SCREENSHOT_THUMBNAIL_LAST_CLEANUP_AT, SCREENSHOT_THUMBNAIL_TARGET_BYTES,
};
use super::{
    is_path_inside_directory, screenshot_image_content_type, Error, HashSet, MetadataCacheDb, Path,
    PathBuf, Result,
};

#[cfg(test)]
use super::{
    add_screenshot_metadata, get_screenshot_metadata, has_vrcx_metadata, png,
    ScreenshotLibraryEntry,
};

const DETAIL_PREFIX: &str = "detail-";

// At most one full PNG decode per queue. Grid work must not block opening a photo.
static THUMBNAIL_GENERATION: Mutex<()> = Mutex::new(());
static DETAIL_GENERATION: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, PartialEq, Eq)]
enum CachedImage {
    Thumbnail,
    Detail,
}

impl CachedImage {
    fn for_path(path: &Path) -> Self {
        if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with(DETAIL_PREFIX))
        {
            Self::Detail
        } else {
            Self::Thumbnail
        }
    }

    fn cache_key(self, path: &str, size_bytes: i64, modified_at: i64) -> String {
        match self {
            Self::Thumbnail => screenshot_thumbnail_cache_key(path, size_bytes, modified_at),
            Self::Detail => screenshot_detail_preview_cache_key(path, size_bytes, modified_at),
        }
    }

    fn file_name(self, cache_key: &str) -> String {
        match self {
            Self::Thumbnail => format!("{cache_key}.webp"),
            Self::Detail => format!("{DETAIL_PREFIX}{cache_key}.webp"),
        }
    }
}

fn thumbnail_path(cache_dir: &Path, stored_path: &str) -> PathBuf {
    let stored_path = Path::new(stored_path);
    if stored_path.is_absolute() {
        stored_path.to_path_buf()
    } else {
        cache_dir.join(stored_path)
    }
}

fn thumbnail_record_path(path: &Path, cache_dir: &Path) -> String {
    path.strip_prefix(cache_dir)
        .map(path_string)
        .unwrap_or_else(|_| path_string(path))
}

fn remove_thumbnail_file(
    path: &Path,
    record_path: &str,
    cache_dir: &Path,
    cache: &MetadataCacheDb,
) -> u64 {
    if path.exists() && !is_path_inside_directory(path, cache_dir) {
        return 0;
    }
    let size = std::fs::metadata(path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    let _ = std::fs::remove_file(path);
    cache.delete_thumbnail_cache_record(record_path);
    size
}

pub(super) fn delete_thumbnail_cache_for_source_paths(
    cache_dir: &Path,
    cache: &MetadataCacheDb,
    source_paths: &[String],
) {
    if source_paths.is_empty() {
        return;
    }
    let source_path_set = source_paths
        .iter()
        .map(String::as_str)
        .collect::<HashSet<_>>();
    for entry in cache.thumbnail_cache_entries() {
        if source_path_set.contains(entry.source_path.as_str()) {
            let path = thumbnail_path(cache_dir, &entry.thumb_path);
            remove_thumbnail_file(&path, &entry.thumb_path, cache_dir, cache);
        }
    }
}

pub(super) fn delete_stale_thumbnail_cache_for_source(
    cache_dir: &Path,
    cache: &MetadataCacheDb,
    source_path: &str,
    size_bytes: i64,
    modified_at: i64,
) {
    for entry in cache.thumbnail_cache_entries_for_source(source_path) {
        let path = thumbnail_path(cache_dir, &entry.thumb_path);
        let kind = CachedImage::for_path(&path);
        let expected = kind.file_name(&kind.cache_key(source_path, size_bytes, modified_at));
        // Older rows can have an empty cache_key. The filename already embeds
        // the version and can refer to the file we have just regenerated.
        if path != cache_dir.join(expected) {
            remove_thumbnail_file(&path, &entry.thumb_path, cache_dir, cache);
        }
    }
}

#[cfg(test)]
pub(super) fn delete_all_thumbnail_cache_files(cache_dir: &Path, cache: &MetadataCacheDb) {
    for file in screenshot_thumbnail_files(cache_dir) {
        let record_path = thumbnail_record_path(&file.path, cache_dir);
        remove_thumbnail_file(&file.path, &record_path, cache_dir, cache);
    }
}

fn cleanup_screenshot_thumbnail_cache(cache_dir: &Path, cache: &MetadataCacheDb) {
    // Only inspect local WebPs. The gallery scan and per-photo lookups invalidate
    // stale sources without probing every remote path or evicting a disconnected NAS.
    let (details, thumbnails): (Vec<_>, Vec<_>) = screenshot_thumbnail_files(cache_dir)
        .into_iter()
        .partition(|file| CachedImage::for_path(&file.path) == CachedImage::Detail);
    trim_thumbnail_cache(
        cache_dir,
        cache,
        thumbnails,
        SCREENSHOT_THUMBNAIL_HARD_LIMIT_BYTES,
        SCREENSHOT_THUMBNAIL_TARGET_BYTES,
    );
    trim_thumbnail_cache(
        cache_dir,
        cache,
        details,
        SCREENSHOT_DETAIL_HARD_LIMIT_BYTES,
        SCREENSHOT_DETAIL_TARGET_BYTES,
    );
}

fn trim_thumbnail_cache(
    cache_dir: &Path,
    cache: &MetadataCacheDb,
    mut files: Vec<ScreenshotThumbnailFile>,
    hard_limit: u64,
    target: u64,
) {
    let mut total_size = files.iter().map(|file| file.size_bytes).sum::<u64>();
    if total_size <= hard_limit {
        return;
    }

    let last_used_by_path = cache.thumbnail_last_used_map();
    let last_used = |file: &ScreenshotThumbnailFile| {
        let record_path = thumbnail_record_path(&file.path, cache_dir);
        last_used_by_path
            .get(&record_path)
            .copied()
            .unwrap_or(file.modified_at / 1000)
    };
    files.sort_by_cached_key(|file| (last_used(file), file.modified_at));
    let now = now_unix_seconds();
    for file in files {
        if total_size <= target || last_used(&file) >= now {
            break;
        }
        let record_path = thumbnail_record_path(&file.path, cache_dir);
        total_size = total_size.saturating_sub(remove_thumbnail_file(
            &file.path,
            &record_path,
            cache_dir,
            cache,
        ));
    }
}

fn cleanup_screenshot_thumbnail_cache_if_due(cache_dir: &Path, cache: &MetadataCacheDb) {
    let now = now_unix_seconds();
    let last_cleanup = SCREENSHOT_THUMBNAIL_LAST_CLEANUP_AT.load(Ordering::Relaxed);
    if now.saturating_sub(last_cleanup) < SCREENSHOT_THUMBNAIL_CLEANUP_INTERVAL_SECONDS {
        return;
    }
    if SCREENSHOT_THUMBNAIL_LAST_CLEANUP_AT
        .compare_exchange(last_cleanup, now, Ordering::AcqRel, Ordering::Relaxed)
        .is_ok()
    {
        cleanup_screenshot_thumbnail_cache(cache_dir, cache);
    }
}

pub fn cached_screenshot_thumbnail(
    path: &str,
    cache_dir: &Path,
    cache: &MetadataCacheDb,
    source_root: &str,
) -> Result<Option<String>> {
    let Some(entry) = cache.indexed_thumbnail(path, source_root)? else {
        return Ok(None);
    };
    let key = screenshot_thumbnail_cache_key(path, entry.size_bytes, entry.modified_at);
    let thumb_path = cache_dir.join(format!("{key}.webp"));
    Ok((entry.cache_key == key
        && thumb_path.is_file()
        && is_path_inside_directory(&thumb_path, cache_dir))
    .then(|| path_string(&thumb_path)))
}

fn validate_screenshot_path(path: &Path, source_root: &Path) -> Result<()> {
    if source_root.as_os_str().is_empty() {
        return Err(Error::Custom(
            "VRChat photos folder is not configured.".into(),
        ));
    }
    if !is_path_inside_directory(path, source_root) {
        return Err(Error::Custom(
            "Screenshot thumbnail source is outside the screenshot folder.".into(),
        ));
    }
    if !path.is_file() || screenshot_image_content_type(path).is_none() {
        return Err(Error::Custom("Unsupported screenshot image.".into()));
    }
    Ok(())
}

fn map_thumbnail_media_error(error: vrcx_0_media::Error) -> Error {
    match error {
        vrcx_0_media::Error::Io(error) => Error::Io(error),
        vrcx_0_media::Error::Custom(message) => Error::Custom(message),
    }
}

pub fn ensure_screenshot_thumbnail(
    path: &str,
    cache_dir: &Path,
    cache: &MetadataCacheDb,
    source_root: &str,
) -> Result<String> {
    ensure_screenshot_thumbnail_in_root(path, cache_dir, cache, Path::new(source_root))
}

pub(super) fn ensure_screenshot_thumbnail_in_root(
    path: &str,
    cache_dir: &Path,
    cache: &MetadataCacheDb,
    source_root: &Path,
) -> Result<String> {
    ensure_cached_image(path, cache_dir, cache, source_root, CachedImage::Thumbnail)
}

pub fn ensure_screenshot_detail_preview(
    path: &str,
    cache_dir: &Path,
    cache: &MetadataCacheDb,
    source_root: &str,
) -> Result<String> {
    ensure_cached_image(
        path,
        cache_dir,
        cache,
        Path::new(source_root),
        CachedImage::Detail,
    )
}

fn ensure_cached_image(
    path: &str,
    cache_dir: &Path,
    cache: &MetadataCacheDb,
    source_root: &Path,
    kind: CachedImage,
) -> Result<String> {
    let source_path = Path::new(path);
    validate_screenshot_path(source_path, source_root)?;
    let (size_bytes, modified_at) =
        screenshot_thumbnail_source_state(source_path).map_err(map_thumbnail_media_error)?;
    let cache_key = kind.cache_key(path, size_bytes, modified_at);
    let file_name = kind.file_name(&cache_key);
    let generation = match kind {
        CachedImage::Thumbnail => &THUMBNAIL_GENERATION,
        CachedImage::Detail => &DETAIL_GENERATION,
    };
    let output = cache_dir.join(&file_name);
    if output.is_file() {
        cache.record_thumbnail_cache(path, &file_name, &cache_key, size_bytes, modified_at);
        return Ok(path_string(&output));
    }

    // Reuse a concurrent request's result instead of decoding the same 8K PNG twice.
    let guard = generation
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if !output.is_file() {
        // A different request may have occupied the queue for several seconds.
        validate_screenshot_path(source_path, source_root)?;
        let bytes = match kind {
            CachedImage::Thumbnail => encode_screenshot_thumbnail_webp(source_path),
            CachedImage::Detail => encode_screenshot_detail_preview_webp(source_path),
        }
        .map_err(map_thumbnail_media_error)?;
        if screenshot_thumbnail_source_state(source_path).map_err(map_thumbnail_media_error)?
            != (size_bytes, modified_at)
        {
            return Err(Error::Custom(
                "Screenshot changed while generating the preview.".into(),
            ));
        }
        std::fs::create_dir_all(cache_dir)?;
        write_thumbnail_atomically(&output, &bytes).map_err(map_thumbnail_media_error)?;
        delete_stale_thumbnail_cache_for_source(cache_dir, cache, path, size_bytes, modified_at);
    }
    cache.record_thumbnail_cache(path, &file_name, &cache_key, size_bytes, modified_at);
    drop(guard);
    cleanup_screenshot_thumbnail_cache_if_due(cache_dir, cache);
    Ok(path_string(&output))
}

pub fn ensure_screenshot_preview(
    path: &str,
    cache_dir: &Path,
    source_root: &str,
) -> Result<String> {
    let source_path = PathBuf::from(path);
    validate_screenshot_path(&source_path, Path::new(source_root))?;
    let (size_bytes, modified_at) =
        screenshot_thumbnail_source_state(&source_path).map_err(map_thumbnail_media_error)?;
    validate_thumbnail_media_source(&source_path, size_bytes).map_err(map_thumbnail_media_error)?;

    let cache_key = screenshot_preview_cache_key(path, size_bytes, modified_at);
    let preview_path = cache_dir.join(format!("{cache_key}.webp"));
    if !preview_path.is_file() {
        std::fs::create_dir_all(cache_dir)?;
        let encoded_bytes =
            encode_screenshot_preview_webp(&source_path).map_err(map_thumbnail_media_error)?;
        write_thumbnail_atomically(&preview_path, &encoded_bytes)
            .map_err(map_thumbnail_media_error)?;
    }
    Ok(path_string(&preview_path))
}

#[cfg(test)]
mod tests;
