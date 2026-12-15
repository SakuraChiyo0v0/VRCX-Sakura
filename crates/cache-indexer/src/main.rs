//! No game session, content access token, or write access to the game folder is needed.
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
    time::Duration,
};
use vrcx_0_asset_cache::scan::{Inventory, PackageKind, Scanner};
use vrcx_0_sync_postgres::dataset::{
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

async fn run() -> Result<(), String> {
    let mode = env::args().nth(1).unwrap_or_default();
    if !matches!(mode.as_str(), "--check" | "--once" | "--watch") || env::args().len() != 2 {
        return Err("Usage: vrcx-0-cache-indexer --check | --once | --watch".into());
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
    loop {
        let result = async {
            let snapshot = read(&mut scanner, &root)?;
            db.publish_cache(&workspace, &owner, &id, &label, &snapshot)
                .await
                .map_err(|_| {
                    "Cannot publish snapshot. Check configuration and PostgreSQL permissions."
                        .to_string()
                })?;
            println!("Published {} entries to {}", snapshot.entries.len(), id);
            Ok::<_, String>(())
        }
        .await;
        if mode == "--once" {
            return result;
        }
        if let Err(error) = result {
            eprintln!("{error}")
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
