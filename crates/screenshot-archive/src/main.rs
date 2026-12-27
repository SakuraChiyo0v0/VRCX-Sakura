use vrcx_0_screenshot_archive::{import, storage};
#[cfg(test)]
mod tests;

use anyhow::{bail, ensure, Context, Result};
use import::{Options, Plan};
use std::{env, io, path::PathBuf};
use storage::{directory, Mount};
use uuid::Uuid;
use vrcx_0_core::vrchat_ids::is_user_id;
use vrcx_0_sync_postgres::dataset::{
    collection::{connection_pool, connection_url},
    screenshots::{Filter, Library},
    DatasetStore,
};

const USAGE: &str = "Usage: vrcx-0-screenshot-archive init | list | (preview|import) <source> [--unknown] [--other] [--players] [--room] [--skip-errors]";

fn setting(name: &str) -> Result<String> {
    env::var(name).with_context(|| format!("missing {name}"))
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mode = args
        .next()
        .context(USAGE)?
        .into_string()
        .map_err(|_| anyhow::anyhow!(USAGE))?;
    if matches!(mode.as_str(), "--help" | "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    ensure!(
        matches!(mode.as_str(), "init" | "preview" | "import" | "list"),
        USAGE
    );
    let owner = setting("VRCX_SCREENSHOT_OWNER")?;
    ensure!(is_user_id(&owner), "expected a VRChat user ID");
    let db = DatasetStore::new(connection_pool(connection_url(&setting(
        "VRCX_SCREENSHOT_DATABASE_URL",
    )?)?));
    let workspace = db
        .probe()
        .await?
        .context("initialize Sakura sync before importing")?;
    let id = if mode == "init" {
        Uuid::new_v4()
    } else {
        setting("VRCX_SCREENSHOT_LIBRARY")?.parse()?
    };
    let lib = Library {
        workspace,
        owner,
        id,
    };
    if mode == "list" {
        ensure!(args.next().is_none(), USAGE);
        for photo in db.screenshot_page(&lib, Filter::default(), 100).await? {
            println!(
                "{} {} {}x{} {}",
                photo.sha256, photo.captured_ms, photo.width, photo.height, photo.format
            );
        }
        return Ok(());
    }
    let mount = Mount {
        lib,
        root: directory(&PathBuf::from(setting("VRCX_SCREENSHOT_ROOT")?))?,
    };
    if mode == "init" {
        ensure!(args.next().is_none(), USAGE);
        mount.initialize()?;
        println!("VRCX_SCREENSHOT_LIBRARY={id}");
        return Ok(());
    }
    let source = PathBuf::from(args.next().context(USAGE)?);
    let mut opts = Options::default();
    let mut skip_errors = false;
    for arg in args {
        match arg.to_str() {
            Some("--unknown") => opts.unknown = true,
            Some("--other") => opts.other = true,
            Some("--players") => opts.players = true,
            Some("--room") => opts.room = true,
            Some("--skip-errors") => skip_errors = true,
            _ => bail!(USAGE),
        }
    }
    println!(
        "Source: {}\nArchive: {}\nWorkspace: {}  Owner: {}  Library: {id}\n{opts:?}",
        source.display(),
        mount.root.display(),
        mount.lib.workspace,
        mount.lib.owner
    );
    let plan = Plan::scan(&db, &mount, &source, &opts).await?;
    let total = plan.items.len();
    println!("Selected unique: {total}, verified existing: {}, source duplicates: {}, original bytes to copy: {}\nUnknown author: {}, other/conflicting: {}, skipped links: {}, errors: {}",
        plan.existing,plan.duplicates,plan.bytes,plan.unknown,plan.other,plan.links,plan.errors);
    ensure!(
        plan.errors == 0 || (skip_errors && total > 0),
        "preview incomplete; review unreadable files or explicitly use --skip-errors"
    );
    if mode == "preview" || total == plan.existing {
        return Ok(());
    }
    println!("Originals may contain private room, location and player data regardless of index options. PostgreSQL stores digest, dimensions, capture time, world, author and avatar when available. Type IMPORT to archive originals and thumbnails. Anything else cancels. Ctrl+C stops after the current photo.");
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    ensure!(line.trim() == "IMPORT", "cancelled before writing");
    let stop = tokio::spawn(tokio::signal::ctrl_c());
    let mut added = 0;
    for (i, item) in plan.items.into_iter().enumerate() {
        if stop.is_finished() {
            stop.await??;
            bail!("stopped after {i}/{total} photos; rerun to resume");
        }
        added +=
            usize::from(item.apply(&db, &mount).await.with_context(|| {
                format!("item {} failed; rerun after resolving the error", i + 1)
            })?);
        eprintln!("{}/{total} verified, {added} newly registered", i + 1);
    }
    Ok(())
}
