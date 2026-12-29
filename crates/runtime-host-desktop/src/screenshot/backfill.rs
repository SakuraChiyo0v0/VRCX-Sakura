use super::*;
use std::collections::BTreeMap;
use std::io;
use std::sync::atomic::AtomicU32;
use vrcx_0_application_game::{
    screenshot_history_backfill, GameLogLocationQueries, ScreenshotHistoryBackfill,
};
use vrcx_0_core::screenshots::{ScreenshotBackfillPhase as Phase, ScreenshotBackfillProgress};
use vrcx_0_media::screenshot_backfill::{Candidate, Skip};

use crate::game_state_store::PersistenceGameStateStore;

mod source;
use source::Photo;

#[derive(Clone, Default, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ScreenshotBackfillReport {
    id: u32,
    directory: String,
    indexed: bool,
    #[serde(skip)]
    refresh_failed: bool,
    eligible: u32,
    unsupported: u32,
    damaged: u32,
    has_players: u32,
    missing_time: u32,
    unknown_author: u32,
    no_history: u32,
    written: u32,
    failed: u32,
    skipped: u32,
    remaining: u32,
}

struct Plan {
    report: ScreenshotBackfillReport,
    files: Vec<(PathBuf, Photo, serde_json::Value)>,
}

#[derive(Default)]
pub(super) struct Batch {
    next: AtomicU32,
    pending: Mutex<Option<Plan>>,
    picked: Mutex<Option<PathBuf>>,
    checking: Mutex<Arc<AtomicBool>>,
    running: Mutex<Option<(u32, Arc<AtomicBool>)>>,
}

impl Plan {
    fn execute(
        mut self,
        cancelled: &AtomicBool,
        on_progress: impl Fn(u32),
        refresh: impl Fn(&Path) -> Result<()>,
    ) -> ScreenshotBackfillReport {
        for (path, candidate, metadata) in self.files {
            if cancelled.load(Ordering::Acquire) {
                break;
            }
            if candidate
                .write(&path, Path::new(&self.report.directory), metadata)
                .is_ok()
            {
                self.report.written += 1;
                if let Err(error) = refresh(&path) {
                    self.report.refresh_failed = true;
                    tracing::warn!(%error, "failed to refresh backfilled screenshot");
                }
            } else {
                self.report.failed += 1;
            }
            on_progress(self.report.written + self.report.failed);
        }
        self.report.remaining = self.report.eligible - self.report.written - self.report.failed;
        self.report
    }
}

fn refresh_entry(cache: &MetadataCacheDb, root: &str, path: &Path) -> Result<()> {
    let stat = std::fs::metadata(path)?;
    let entry = screenshot::screenshot_library_entry_from_path(root, path, &stat)
        .filter(|entry| entry.metadata_json.is_some())
        .ok_or_else(|| io::Error::other("could not read updated metadata"))?;
    let _guard = cache.lock_library_index();
    cache.replace_library_entries(root, &HashSet::new(), &[entry], false)?;
    Ok(())
}

impl DesktopScreenshotRuntime {
    pub fn backfill_accounts(&self) -> Result<BTreeMap<String, String>> {
        Ok(PersistenceGameStateStore::new(Arc::clone(&self.db)).screenshot_history_accounts()?)
    }

    pub fn grant_backfill_folder(&self, path: PathBuf) -> String {
        let display = path.to_string_lossy().into_owned();
        *self.backfill.picked.lock().unwrap() = Some(path);
        display
    }

    pub fn preview_backfill(
        &self,
        folder: String,
        include_subfolders: bool,
        account: String,
        use_index: bool,
    ) -> Result<Option<ScreenshotBackfillReport>> {
        let directory = PathBuf::from(&folder);
        let picked = self.backfill.picked.lock().unwrap().as_ref() == Some(&directory);
        if !picked && !self.directories.paths().contains(&folder) {
            return Err(io::Error::other("Unknown screenshot folder").into());
        }
        let id = self.backfill.next.fetch_add(1, Ordering::Relaxed) + 1;
        let cancelled = Arc::new(AtomicBool::new(false));
        *self.backfill.checking.lock().unwrap() = Arc::clone(&cancelled);
        let store = PersistenceGameStateStore::new(Arc::clone(&self.db));
        let accounts = store.screenshot_history_accounts()?;
        if !accounts.contains_key(&account) {
            return Err(io::Error::other("Unknown account").into());
        }
        let root = self.folder_root(&folder).filter(|_| use_index);
        let Some(mut plan) = Self::plan_backfill(
            &store,
            directory,
            include_subfolders,
            (&accounts, &account),
            root.as_deref().map(|r| (&self.cache, r)),
            &cancelled,
            |mut progress| {
                progress.id = id;
                self.event_bus.emit(progress);
            },
        )?
        else {
            return Ok(None);
        };
        plan.report.id = id;
        let report = plan.report.clone();
        *self.backfill.pending.lock().unwrap() = Some(plan);
        Ok(Some(report))
    }

    pub fn cancel_backfill_check(&self) {
        self.backfill
            .checking
            .lock()
            .unwrap()
            .store(true, Ordering::Release);
    }

    fn plan_backfill(
        store: &dyn GameLogLocationQueries,
        directory: PathBuf,
        include_subfolders: bool,
        history: (&BTreeMap<String, String>, &str),
        index: Option<(&MetadataCacheDb, &str)>,
        cancelled: &AtomicBool,
        on_progress: impl Fn(ScreenshotBackfillProgress),
    ) -> Result<Option<Plan>> {
        let (accounts, account) = history;
        let mut report = ScreenshotBackfillReport {
            directory: directory.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let mut paths = Vec::new();
        if let Some((cache, root)) = index {
            on_progress(ScreenshotBackfillProgress::default());
            paths = source::indexed_files(cache, root, &directory, include_subfolders, cancelled)?;
            report.indexed = !paths.is_empty();
        }
        if !report.indexed {
            paths = source::scan_files(
                &directory,
                include_subfolders,
                cancelled,
                &mut report,
                &on_progress,
            )?;
        }
        if cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        let total = paths.len() as u32;
        let mut files = Vec::new();
        let progress = |processed| {
            on_progress(ScreenshotBackfillProgress {
                phase: Phase::Matching,
                processed,
                total,
                ..Default::default()
            })
        };
        progress(0);
        let mut last = Instant::now();
        for (index, (path, row)) in paths.into_iter().enumerate() {
            if cancelled.load(Ordering::Acquire) {
                return Ok(None);
            }
            match Photo::inspect(&path, row.as_ref(), &directory) {
                Err(Skip::Unsupported) => report.unsupported += 1,
                Err(Skip::Damaged) => report.damaged += 1,
                Err(Skip::HasPlayers) => report.has_players += 1,
                Err(Skip::MissingTime) => report.missing_time += 1,
                Ok(candidate) => match screenshot_history_backfill(
                    store,
                    accounts,
                    account,
                    &candidate.author_id,
                    candidate.captured_at,
                    &candidate.world_id,
                )? {
                    ScreenshotHistoryBackfill::Metadata(metadata) => {
                        files.push((path, candidate, metadata))
                    }
                    ScreenshotHistoryBackfill::UnknownAuthor => report.unknown_author += 1,
                    ScreenshotHistoryBackfill::NoHistory => report.no_history += 1,
                },
            }
            let processed = index as u32 + 1;
            if processed == 1 || processed == total || last.elapsed() >= Duration::from_millis(120)
            {
                progress(processed);
                last = Instant::now();
            }
        }
        if cancelled.load(Ordering::Acquire) {
            return Ok(None);
        }
        report.eligible = files.len() as u32;
        report.skipped = report.unsupported
            + report.damaged
            + report.has_players
            + report.missing_time
            + report.unknown_author
            + report.no_history;
        Ok(Some(Plan { report, files }))
    }

    pub fn run_backfill(&self, id: u32) -> Result<ScreenshotBackfillReport> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let plan = {
            let mut running = self.backfill.running.lock().unwrap();
            if running.is_some() {
                return Err(io::Error::other("Backfill already running").into());
            }
            let plan = self
                .backfill
                .pending
                .lock()
                .unwrap()
                .take_if(|p| p.report.id == id)
                .ok_or_else(|| io::Error::other("Preview expired"))?;
            *running = Some((id, cancelled.clone()));
            plan
        };
        let total = plan.report.eligible;
        let root = self.folder_root(&plan.report.directory);
        let report = plan.execute(
            &cancelled,
            |processed| {
                self.event_bus.emit(ScreenshotBackfillProgress {
                    id,
                    phase: Phase::Writing,
                    folder: None,
                    processed,
                    total,
                });
            },
            |path| {
                if let Some(root) = &root {
                    refresh_entry(&self.cache, root, path)?;
                }
                Ok(())
            },
        );
        if root.is_some() && report.written > 0 {
            self.notify_index_refresh(ScreenshotLibraryScanStatus {
                changed: report.written,
                indexed: report.written,
                scanned: report.written,
                ..Default::default()
            });
        }
        *self.backfill.running.lock().unwrap() = None;
        Ok(report)
    }

    pub fn should_scan_after_backfill(&self, report: &ScreenshotBackfillReport) -> bool {
        report.refresh_failed && self.folder_root(&report.directory).is_some()
    }

    pub fn cancel_backfill(&self, id: u32) {
        let running = self.backfill.running.lock().unwrap();
        if let Some((active, cancelled)) = running.as_ref() {
            if *active == id {
                cancelled.store(true, Ordering::Release);
            }
        }
        self.backfill
            .pending
            .lock()
            .unwrap()
            .take_if(|p| p.report.id == id);
    }
}

#[cfg(test)]
mod tests;
