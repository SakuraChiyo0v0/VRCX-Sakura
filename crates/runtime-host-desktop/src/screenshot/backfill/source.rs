use super::*;
use vrcx_0_outbound_adapters::screenshots::backfill::Input;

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
