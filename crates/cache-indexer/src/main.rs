//! Default modes are read-only. Only --watch-cleanup accepts confirmed old-version requests.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use vrcx_0_asset_cache::{
    cleanup::{clean_versions, CacheCleanupStatus},
    scan::{Inventory, PackageKind, Scanner},
};
use vrcx_0_sync_postgres::dataset::{
    cache::CacheCleaner,
    collection::{connection_pool, connection_url},
    DatasetStore,
};

fn setting(key: &str) -> Result<String, String> {
    env::var(key)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("Missing {key}"))
}

fn read(scanner: &mut Scanner, root: &Path) -> Result<Inventory, String> {
    scanner.scan(root).map_err(|e| {
        format!(
            "Cache scan failed ({:?}). Check the mount and markers. Previous snapshot preserved.",
            e.kind()
        )
    })
}

struct Publisher {
    db: DatasetStore,
    workspace: String,
    owner: String,
    id: String,
    label: String,
    root: PathBuf,
    scanner: Scanner,
}

impl Publisher {
    async fn publish(&mut self) -> Result<(), String> {
        let snapshot = read(&mut self.scanner, &self.root)?;
        self.db
            .publish_cache(
                &self.workspace,
                &self.owner,
                &self.id,
                &self.label,
                &snapshot,
            )
            .await
            .map_err(|_| {
                "Cannot publish snapshot. Check configuration and PostgreSQL permissions."
                    .to_string()
            })?;
        println!(
            "Published {} entries to {}",
            snapshot.entries.len(),
            self.id
        );
        Ok(())
    }

    async fn serve_cleanup(&mut self, cleaner: &CacheCleaner) -> Result<(), String> {
        let until = tokio::time::Instant::now() + Duration::from_secs(90);
        let failure = "Cannot process cleanup. Check the optional schema, worker and permissions.";
        while tokio::time::Instant::now() < until {
            if let Some(task) = cleaner.poll(&self.db).await.map_err(|_| failure)? {
                let results = match clean_versions(&self.root, &task.items) {
                    Ok(statuses) => statuses,
                    Err(_) => vec![CacheCleanupStatus::Failed; task.items.len()],
                };
                let refreshed = self.publish().await;
                cleaner
                    .finish(&self.db, &task, &results)
                    .await
                    .map_err(|_| failure)?;
                refreshed?;
                let removed = results
                    .iter()
                    .filter(|s| **s == CacheCleanupStatus::Removed)
                    .count();
                println!(
                    "Cleaned {removed} of {} confirmed old versions",
                    results.len()
                );
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
        Ok(())
    }
}

async fn run() -> Result<(), String> {
    let mode = env::args().nth(1).unwrap_or_default();
    if !matches!(
        mode.as_str(),
        "--check" | "--once" | "--watch" | "--watch-cleanup"
    ) || env::args().len() != 2
    {
        return Err(
            "Usage: vrcx-0-cache-indexer --check | --once | --watch | --watch-cleanup".into(),
        );
    }
    let root = PathBuf::from(setting("VRCX_CACHE_ROOT")?);
    // Standalone worker. The multi-thread runtime keeps PostgreSQL I/O
    // available on worker threads while this main thread walks the mount.
    let mut scanner = Scanner::default();
    if mode == "--check" {
        let inv = read(&mut scanner, &root)?;
        let count = inv
            .entries
            .iter()
            .filter(|e| e.kind == PackageKind::World)
            .count();
        println!(
            "{} entries, {count} scene packages, {} empty or unrecognized folders",
            inv.entries.len(),
            inv.skipped
        );
        return Ok(());
    }
    let owner = setting("VRCX_CACHE_OWNER")?;
    let id = setting("VRCX_CACHE_STORE")?;
    let label = env::var("VRCX_CACHE_LABEL").unwrap_or_else(|_| id.clone());
    let url = fs::read_to_string(setting("VRCX_CACHE_DATABASE_FILE")?)
        .map_err(|_| "Cannot read database connection file")?;
    let options = connection_url(url.trim()).map_err(|_| "Invalid PostgreSQL connection")?;
    let db = DatasetStore::new(connection_pool(options));
    let workspace = db
        .probe()
        .await
        .map_err(|_| "Cannot connect to dataset")?
        .ok_or("First connect Sakura to this database")?;
    let cleaner = if mode == "--watch-cleanup" {
        Some(CacheCleaner::new(&workspace, &owner, &id).map_err(|_| "Invalid cleanup scope")?)
    } else {
        None
    };
    let mut publisher = Publisher {
        db,
        workspace,
        owner,
        id,
        label,
        root,
        scanner,
    };
    loop {
        let result = publisher.publish().await;
        if mode == "--once" {
            return result;
        }
        if let Err(error) = result {
            eprintln!("{error}");
        } else if let Some(cleaner) = &cleaner {
            match publisher.serve_cleanup(cleaner).await {
                Ok(()) => continue,
                Err(e) => eprintln!("{e}"),
            }
        }
        tokio::time::sleep(Duration::from_secs(90)).await;
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
