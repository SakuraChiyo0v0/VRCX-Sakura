use super::*;
use vrcx_0_core::screenshots::{screenshot_capture_time, ScreenshotMetadata};
use vrcx_0_persistence::screenshot_cache::{
    BackfillIndexEntry, NAS_INDEX_VERSION, SCREENSHOT_LIBRARY_INDEX_VERSION,
};

pub(super) struct Photo {
    pub captured_at: i64,
    pub author_id: String,
    pub world_id: String,
    source: Source,
}

enum Source {
    Original(Box<Candidate>),
    Index { size: i64, modified: i64 },
}

impl Photo {
    fn cached(row: &BackfillIndexEntry) -> Option<std::result::Result<Self, Skip>> {
        if !matches!(
            row.index_version,
            SCREENSHOT_LIBRARY_INDEX_VERSION | NAS_INDEX_VERSION
        ) || row.size_bytes <= 0
            || row.modified_at <= 0
        {
            return None;
        }
        let meta: ScreenshotMetadata = match (&row.metadata_json, row.error.as_deref()) {
            (Some(json), None) => serde_json::from_str(json).ok()?,
            // An empty description is a valid backfill target. Never use filesystem
            // modification time as the time of a visit.
            (None, Some("Image has no valid metadata.")) => ScreenshotMetadata::default(),
            _ => return None,
        };
        if meta.error.is_some() {
            return None;
        }
        if !meta.players.is_empty() {
            return Some(Err(Skip::HasPlayers));
        }
        let Some(captured_at) =
            screenshot_capture_time(meta.timestamp.as_deref(), row.path.file_name()?.to_str()?)
        else {
            return Some(Err(Skip::MissingTime));
        };
        let world_id = if meta.application.as_deref() == Some("VRChat")
            || row.index_version == NAS_INDEX_VERSION
        {
            meta.world
                .id
                .split(':')
                .next()
                .unwrap_or_default()
                .to_owned()
        } else {
            String::new()
        };
        Some(Ok(Self {
            captured_at,
            author_id: if meta.author.id.starts_with("usr_") {
                meta.author.id
            } else {
                String::new()
            },
            world_id,
            source: Source::Index {
                size: row.size_bytes,
                modified: row.modified_at,
            },
        }))
    }

    pub fn inspect(
        path: &Path,
        row: Option<&BackfillIndexEntry>,
        directory: &Path,
    ) -> std::result::Result<Self, Skip> {
        if let Some(row) = row {
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                return Err(Skip::Unsupported);
            }
            if let Some(result) = Self::cached(row) {
                return result;
            }
            if !screenshot::is_path_inside_directory(path, directory) {
                return Err(Skip::Damaged);
            }
        }
        let candidate = Candidate::inspect(path)?;
        Ok(Self {
            captured_at: candidate.captured_at,
            author_id: candidate.author_id.clone(),
            world_id: candidate.xmp_world_id.clone(),
            source: Source::Original(Box::new(candidate)),
        })
    }

    pub fn write(
        self,
        path: &Path,
        directory: &Path,
        metadata: serde_json::Value,
    ) -> io::Result<()> {
        if !screenshot::is_path_inside_directory(path, directory) {
            return Err(io::Error::other("screenshot outside selected directory"));
        }
        match self.source {
            Source::Original(candidate) => candidate.write(path, metadata),
            Source::Index { size, modified } => {
                // An index row is only a hint. Only the original may supply PNG
                // offsets, unknown fields and the final decision to write.
                let candidate = Candidate::inspect(path)
                    .map_err(|_| io::Error::other("screenshot no longer eligible"))?;
                if !candidate.matches_index_version(size, modified)
                    || candidate.captured_at != self.captured_at
                    || candidate.author_id != self.author_id
                    || (!candidate.xmp_world_id.is_empty()
                        && candidate.xmp_world_id != self.world_id)
                {
                    return Err(io::Error::other("screenshot changed since indexing"));
                }
                candidate.write(path, metadata)
            }
        }
    }
}

pub(super) type Input = (PathBuf, Option<BackfillIndexEntry>);

pub(super) fn indexed_files(
    cache: &MetadataCacheDb,
    root: &str,
    directory: &Path,
    recursive: bool,
    cancelled: &AtomicBool,
) -> Result<Vec<Input>> {
    let depth = directory.components().count();
    let rows = cache.backfill_entries(root, cancelled)?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let row_depth = row.path.components().count();
            if !screenshot::path_starts_with(&row.path, directory)
                || row
                    .path
                    .components()
                    .any(|c| c == std::path::Component::ParentDir)
                || row_depth <= depth
                || (!recursive && row_depth != depth + 1)
            {
                return None;
            }
            Some((row.path.clone(), Some(row)))
        })
        .collect())
}

pub(super) fn scan_files(
    directory: &Path,
    recursive: bool,
    cancelled: &AtomicBool,
    report: &mut ScreenshotBackfillReport,
    emit: &impl Fn(ScreenshotBackfillProgress),
) -> Result<Vec<Input>> {
    let mut folders = vec![directory.to_owned()];
    let mut paths = Vec::new();
    while let Some(folder) = folders.pop() {
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        let progress = |count| {
            emit(ScreenshotBackfillProgress {
                phase: Phase::Scanning,
                folder: Some(folder.to_string_lossy().into_owned()),
                processed: count,
                ..Default::default()
            })
        };
        // A network read_dir can block before returning its first entry.
        progress(paths.len() as u32);
        if cancelled.load(Ordering::Acquire) {
            break;
        }
        let mut last = Instant::now();
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) if folder == directory => return Err(error.into()),
            Err(_) => {
                report.damaged += 1;
                continue;
            }
        };
        for entry in entries {
            if cancelled.load(Ordering::Acquire) {
                return Ok(paths);
            }
            match entry.and_then(|e| Ok((e.file_type()?, e.path()))) {
                Ok((kind, path)) if kind.is_dir() => {
                    if recursive {
                        folders.push(path);
                    }
                }
                Ok((_, path)) => {
                    paths.push((path, None));
                    if paths.len() == 1 || last.elapsed() >= Duration::from_millis(120) {
                        progress(paths.len() as u32);
                        last = Instant::now();
                    }
                }
                Err(_) => report.damaged += 1,
            }
        }
    }
    Ok(paths)
}
