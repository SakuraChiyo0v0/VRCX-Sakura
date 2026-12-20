use std::collections::hash_map::Entry;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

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
    detail_generation_slots, path_string, thumbnail_generation_slots,
    SCREENSHOT_DETAIL_HARD_LIMIT_BYTES, SCREENSHOT_DETAIL_TARGET_BYTES,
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

/// Bounds how many full image decodes run at once. A single 8K PNG decode
/// dominates thumbnail cost, so the grid warms up in parallel instead of
/// serialising every photo behind one global lock.
struct GenerationLimiter {
    available: Mutex<usize>,
    released: Condvar,
}

impl GenerationLimiter {
    fn new(slots: usize) -> Self {
        Self {
            available: Mutex::new(slots.max(1)),
            released: Condvar::new(),
        }
    }

    fn acquire(&self) -> GenerationSlot<'_> {
        let mut available = self
            .available
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while *available == 0 {
            available = self
                .released
                .wait(available)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        *available -= 1;
        GenerationSlot { limiter: self }
    }
}

struct GenerationSlot<'a> {
    limiter: &'a GenerationLimiter,
}

impl Drop for GenerationSlot<'_> {
    fn drop(&mut self) {
        let mut available = self
            .limiter
            .available
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *available += 1;
        self.limiter.released.notify_one();
    }
}

// Grid work must not block opening a photo, so the two queues stay separate.
static THUMBNAIL_GENERATION: OnceLock<GenerationLimiter> = OnceLock::new();
static DETAIL_GENERATION: OnceLock<GenerationLimiter> = OnceLock::new();

fn limiter(kind: CachedImage) -> &'static GenerationLimiter {
    match kind {
        CachedImage::Thumbnail => THUMBNAIL_GENERATION
            .get_or_init(|| GenerationLimiter::new(thumbnail_generation_slots())),
        CachedImage::Detail => {
            DETAIL_GENERATION.get_or_init(|| GenerationLimiter::new(detail_generation_slots()))
        }
    }
}

/// Marks an output file as finished so waiting requests stop blocking.
struct OutputGate {
    finished: Mutex<bool>,
    released: Condvar,
}

impl OutputGate {
    fn new() -> Self {
        Self {
            finished: Mutex::new(false),
            released: Condvar::new(),
        }
    }

    fn wait_until_finished(&self) {
        let mut finished = self
            .finished
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while !*finished {
            finished = self
                .released
                .wait(finished)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    fn finish(&self) {
        *self
            .finished
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = true;
        self.released.notify_all();
    }
}

/// Serialises requests for one output file so a photo is never decoded twice.
struct OutputLocks {
    in_flight: Mutex<HashMap<String, Arc<OutputGate>>>,
}

static OUTPUT_LOCKS: OnceLock<OutputLocks> = OnceLock::new();

fn output_locks() -> &'static OutputLocks {
    OUTPUT_LOCKS.get_or_init(|| OutputLocks {
        in_flight: Mutex::new(HashMap::new()),
    })
}

/// Owns the generation turn for one output file. Waiting requests hold the
/// same lock but must not release the gate they did not open.
struct OutputLock {
    file_name: String,
    gate: Arc<OutputGate>,
    owner: bool,
}

impl Drop for OutputLock {
    fn drop(&mut self) {
        if !self.owner {
            return;
        }
        // Wake waiters first so they can reuse the file this request produced.
        self.gate.finish();
        if let Ok(mut in_flight) = output_locks().in_flight.lock() {
            // Only clear the entry if it still refers to this gate, so a newer
            // request that already queued behind us keeps its own entry.
            if in_flight
                .get(&self.file_name)
                .is_some_and(|current| Arc::ptr_eq(current, &self.gate))
            {
                in_flight.remove(&self.file_name);
            }
        }
    }
}

fn lock_output(file_name: &str) -> OutputLock {
    let (gate, owner) = {
        let mut in_flight = output_locks()
            .in_flight
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match in_flight.entry(file_name.to_owned()) {
            Entry::Occupied(entry) => (entry.get().clone(), false),
            Entry::Vacant(entry) => (entry.insert(Arc::new(OutputGate::new())).clone(), true),
        }
    };
    if !owner {
        gate.wait_until_finished();
    }
    OutputLock {
        file_name: file_name.to_owned(),
        gate,
        owner,
    }
}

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

/// Checks whether a grid thumbnail already exists using indexed file state,
/// so a prewarm pass can skip it without a round trip to the share.
pub(super) fn has_cached_thumbnail(
    path: &str,
    size_bytes: i64,
    modified_at: i64,
    cache_dir: &Path,
) -> bool {
    let kind = CachedImage::Thumbnail;
    let file_name = kind.file_name(&kind.cache_key(path, size_bytes, modified_at));
    cache_dir.join(file_name).is_file()
}

/// Generates grid thumbnails for indexed photos ahead of the gallery opening
/// them. `entries` pairs a path with its indexed size and modified time.
/// Decoding is bounded by the shared limiter, so this never outruns the UI.
pub(super) fn prewarm_screenshot_thumbnails(
    entries: &[(String, i64, i64)],
    cache_dir: &Path,
    cache: &MetadataCacheDb,
    source_root: &Path,
    stop: &(dyn Fn() -> bool + Sync),
) -> usize {
    let pending: Vec<&(String, i64, i64)> = entries
        .iter()
        .filter(|(path, size_bytes, modified_at)| {
            !has_cached_thumbnail(path, *size_bytes, *modified_at, cache_dir)
        })
        .collect();
    if pending.is_empty() {
        return 0;
    }

    let next = AtomicUsize::new(0);
    let generated = AtomicUsize::new(0);
    // Leave one decode slot free so the gallery never queues behind prewarm.
    let workers = thumbnail_generation_slots()
        .saturating_sub(1)
        .max(1)
        .min(pending.len());
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                if stop() {
                    return;
                }
                let index = next.fetch_add(1, Ordering::Relaxed);
                if index >= pending.len() {
                    return;
                }
                let (path, _, _) = pending[index];
                if ensure_screenshot_thumbnail_in_root(path, cache_dir, cache, source_root).is_ok()
                {
                    generated.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    generated.load(Ordering::Relaxed)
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

/// Attempts an encode before giving up. A NAS share can drop a connection
/// mid-read (Windows reports "unexpected network error"), which is transient
/// and worth retrying. Corrupt or oversized sources fail fast instead, so a
/// bad file never costs three full 8K decodes.
const ENCODE_ATTEMPTS: usize = 3;

fn is_retryable_io_error(error: &std::io::Error) -> bool {
    if matches!(
        error.kind(),
        std::io::ErrorKind::Interrupted
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionRefused
            | std::io::ErrorKind::BrokenPipe
            | std::io::ErrorKind::TimedOut
            | std::io::ErrorKind::UnexpectedEof
            | std::io::ErrorKind::WouldBlock
    ) {
        return true;
    }
    // Windows reports most SMB transport faults as `Uncategorized`, so match the
    // raw codes too: an unexpected network error (59), a dropped or refused
    // connection (64, 51, 54), a busy share (170) and a vanished device (55).
    matches!(error.raw_os_error(), Some(51 | 54 | 55 | 59 | 64 | 170))
}

fn encode_with_retry(source_path: &Path, kind: CachedImage) -> Result<Vec<u8>> {
    for attempt in 0..ENCODE_ATTEMPTS {
        // Scope the slot to the encode so a backoff sleep never holds one.
        let result = {
            let _slot = limiter(kind).acquire();
            match kind {
                CachedImage::Thumbnail => encode_screenshot_thumbnail_webp(source_path),
                CachedImage::Detail => encode_screenshot_detail_preview_webp(source_path),
            }
        };
        match result {
            Ok(bytes) => return Ok(bytes),
            Err(vrcx_0_media::Error::Io(error))
                if attempt + 1 < ENCODE_ATTEMPTS && is_retryable_io_error(&error) =>
            {
                tracing::debug!(
                    path = %source_path.display(),
                    attempt = attempt + 1,
                    %error,
                    "retrying screenshot thumbnail encode"
                );
                // The slot is already released, so other photos keep decoding.
                std::thread::sleep(std::time::Duration::from_millis(200 * (attempt as u64 + 1)));
            }
            Err(error) => return Err(map_thumbnail_media_error(error)),
        }
    }
    unreachable!("the loop returns on the final attempt")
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
    let output = cache_dir.join(&file_name);
    if output.is_file() {
        cache.record_thumbnail_cache(path, &file_name, &cache_key, size_bytes, modified_at);
        return Ok(path_string(&output));
    }

    // Reuse a concurrent request's result instead of decoding the same 8K PNG
    // twice, while letting unrelated photos decode in parallel.
    let _output_lock = lock_output(&file_name);
    if !output.is_file() {
        // A different request may have occupied the queue for several seconds.
        validate_screenshot_path(source_path, source_root)?;
        let bytes = encode_with_retry(source_path, kind)?;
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
