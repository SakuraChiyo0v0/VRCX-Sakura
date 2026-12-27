use super::*;
use crate::storage::{digest, verify};
use sqlx::{postgres::PgConnectOptions, PgPool};
use std::{fs, path::Path, str::FromStr};
use tempfile::tempdir;
use vrcx_0_media::screenshot_metadata::write_vrcx_metadata;

fn user() -> String {
    format!("usr_{}", Uuid::new_v4())
}

fn library(root: &Path, workspace: String) -> Mount {
    let mount = Mount {
        root: directory(root).unwrap(),
        lib: Library {
            workspace,
            owner: user(),
            id: Uuid::new_v4(),
        },
    };
    mount.initialize().unwrap();
    mount
}

#[test]
fn binding_and_no_overwrite() {
    let root = tempdir().unwrap();
    let mut mount = library(root.path(), Uuid::new_v4().to_string());
    assert!(mount.initialize().is_err());
    assert!(mount.paths("../bad", "png").is_err());
    let bytes = b"original";
    let sha = digest(&bytes[..]).unwrap();
    let (path, _) = mount.paths(&sha, "png").unwrap();
    assert!(mount.publish(&path, &sha, &b"bad"[..]).is_err());
    assert!(!path.exists());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| mount.publish(&path, &sha, &bytes[..]).unwrap());
        }
    });
    assert!(verify(&path, &sha).unwrap());
    fs::write(&path, b"different").unwrap();
    assert!(mount.publish(&path, &sha, &bytes[..]).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"different");
    mount.lib.id = Uuid::new_v4();
    assert!(mount.check().is_err());
}

fn picture(path: &Path, owner: &str, player: &str, world: &str, avatar: &str) {
    image::RgbImage::new(32, 16).save(path).unwrap();
    let json = serde_json::json!({
        "application":"VRCX","version":2,
        "timestamp":"2026-01-01T00:00:00Z",
        "author":{"id":owner,"avatarId":avatar},
        "world":{"id":world,"name":"Snow","instanceId":format!("{world}:123~private(hidden)")},
        "players":[{"id":player},{"id":player}],
        "inferredFromHistory":true,"note":"never index this"
    });
    assert!(write_vrcx_metadata(
        &json.to_string(),
        path.to_str().unwrap()
    ));
}

#[tokio::test]
#[ignore = "requires an explicitly configured mounted test library and sakura_lab_* database"]
async fn mounted_incremental_upload() -> Result<()> {
    use crate::import::Item;
    let options = PgConnectOptions::from_str(&setting("VRCX_ARCHIVE_LAB_URL")?)?;
    ensure!(
        options
            .get_database()
            .is_some_and(|name| name.starts_with("sakura_lab_")),
        "dedicated lab database required"
    );
    let db = DatasetStore::new(PgPool::connect_with(options.clone()).await?);
    let reader = DatasetStore::new(PgPool::connect_with(options).await?);
    let mount = Mount {
        root: directory(Path::new(&setting("VRCX_ARCHIVE_LAB_ROOT")?))?,
        lib: Library {
            workspace: db.probe().await?.context("missing test workspace")?,
            owner: setting("VRCX_ARCHIVE_LAB_OWNER")?,
            id: setting("VRCX_ARCHIVE_LAB_ID")?.parse()?,
        },
    };
    mount.check()?;
    let src = tempdir()?;
    let path = src.path().join("test.png");
    let player = user();
    let world = format!("wrld_{}", Uuid::new_v4());
    let avatar = format!("avtr_{}", Uuid::new_v4());
    picture(&path, &mount.lib.owner, &player, &world, &avatar);
    let hash = digest(fs::File::open(&path)?)?;
    let (original, thumb) = mount.paths(&hash, "png")?;
    let mut item = Item::automatic(&mount, src.path(), &path, true, false)?;
    assert!(item.apply_checked(&db, &mount, || false).await.is_err());
    assert!(!original.try_exists()? && !thumb.try_exists()?);
    let mut wrong = mount.lib.clone();
    wrong.owner = user();
    let other = Mount {
        root: mount.root.clone(),
        lib: wrong,
    };
    assert!(Item::automatic(&other, src.path(), &path, true, false).is_err());
    assert!(item.apply_checked(&db, &mount, || true).await?);
    let mut replay = Item::automatic(&mount, src.path(), &path, true, true)?;
    assert!(!replay.apply_checked(&reader, &mount, || true).await?);
    let rows = reader
        .screenshot_page(
            &mount.lib,
            Filter {
                world: Some(&world),
                ..Default::default()
            },
            10,
        )
        .await?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].players, vec![player]);
    assert!(rows[0].instance_id.is_none());
    assert!(verify(&original, &hash)? && verify(&thumb, &rows[0].thumbnail_sha256)?);
    Ok(())
}

#[tokio::test]
#[ignore = "requires a dedicated loopback VRCX_SCREENSHOT_TEST_URL"]
async fn archive_replay_and_scoped_search() -> Result<()> {
    let opts = PgConnectOptions::from_str(&setting("VRCX_SCREENSHOT_TEST_URL")?)?;
    assert!(opts.get_host().parse::<std::net::IpAddr>()?.is_loopback());
    assert_eq!(opts.get_database(), Some("vrcx_dataset_test_screenshots"));
    let db = DatasetStore::new(PgPool::connect_with(opts.clone()).await?);
    let reader = DatasetStore::new(PgPool::connect_with(opts).await?);
    let workspace = db.initialize().await?;
    let rev = db.head(&workspace).await?;
    let root = tempdir()?;
    let source = tempdir()?;
    let mount = library(root.path(), workspace);
    let lib = &mount.lib;
    let path = source.path().join("first.png");
    let player = user();
    let world = format!("wrld_{}", Uuid::new_v4());
    let avatar = format!("avtr_{}", Uuid::new_v4());
    picture(&path, &lib.owner, &player, &world, &avatar);
    let bytes = fs::read(&path)?;
    let second = source.path().join("second.png");
    fs::copy(&path, &second)?;
    let other = source.path().join("other.png");
    picture(&other, &user(), &player, &world, &avatar);
    image::RgbImage::new(16, 16).save(source.path().join("unknown.jpg"))?;
    let scan = |options| Plan::scan(&db, &mount, source.path(), options);
    let defaults = Options::default();
    assert!(Plan::scan(&db, &mount, root.path(), &defaults)
        .await
        .is_err());
    let broken = source.path().join("unreadable.png");
    fs::write(&broken, b"not a png")?;
    assert_eq!(scan(&defaults).await?.errors, 1);
    fs::remove_file(broken)?;
    let mut plan = scan(&defaults).await?;
    assert_eq!(
        (plan.items.len(), plan.duplicates, plan.other, plan.unknown),
        (1, 1, 1, 1)
    );
    assert_eq!(plan.bytes, bytes.len() as i64);
    assert_eq!(fs::read_dir(root.path())?.count(), 1);
    assert!(db
        .screenshot_page(lib, Filter::default(), 10)
        .await?
        .is_empty());
    fs::write(&path, b"changed")?;
    assert!(plan.items.pop().unwrap().apply(&db, &mount).await.is_err());
    assert_eq!(fs::read_dir(root.path())?.count(), 1);
    fs::write(&path, &bytes)?;
    // Simulate interruption after publishing the original, before SQL registration.
    let sha = digest(bytes.as_slice())?;
    let (orphan, _) = mount.paths(&sha, "png")?;
    mount.publish(&orphan, &sha, bytes.as_slice())?;
    let retry = scan(&defaults).await?;
    assert_eq!((retry.bytes, retry.existing), (0, 0));
    assert!(db
        .screenshot_page(lib, Filter::default(), 10)
        .await?
        .is_empty());
    let a = scan(&defaults).await?.items.pop().unwrap();
    let b = scan(&defaults).await?.items.pop().unwrap();
    let (left, right) = tokio::join!(a.apply(&db, &mount), b.apply(&reader, &mount));
    assert_ne!(left?, right?);
    let first = reader
        .screenshot_page(lib, Filter::default(), 1)
        .await?
        .pop()
        .unwrap();
    assert!(first.players.is_empty() && first.instance_id.is_none());
    let (original, thumb) = mount.paths(&first.sha256, "png")?;
    assert_eq!(fs::read(&original)?, bytes);
    assert_eq!(fs::read(&path)?, bytes);
    assert!(image::open(&thumb).is_ok());
    let plan = scan(&defaults).await?;
    assert_eq!((plan.existing, plan.bytes), (1, 0));
    fs::remove_file(&thumb)?;
    let full = Options {
        players: true,
        room: true,
        unknown: true,
        other: true,
    };
    let plan = scan(&full).await?;
    assert_eq!(plan.items.len(), 3);
    for item in plan.items {
        item.apply(&db, &mount).await?;
    }
    assert!(verify(&thumb, &first.thumbnail_sha256)?);
    let selected = reader
        .screenshot_page(
            lib,
            Filter {
                world: Some(&world),
                avatar: Some(&avatar),
                player: Some(&player),
                before: None,
            },
            10,
        )
        .await?;
    assert_eq!(selected.len(), 1);
    let p = &selected[0];
    assert!(p.inferred);
    assert_eq!(p.players, vec![player]);
    assert_eq!(p.instance_id.as_deref(), Some("123"));
    let mut conflict = p.clone();
    conflict.size_bytes += 1;
    assert!(db.register_screenshot(lib, &conflict).await.is_err());
    assert!(db
        .register_screenshot(
            &Library {
                owner: user(),
                ..lib.clone()
            },
            p
        )
        .await
        .is_err());
    let page = reader.screenshot_page(lib, Filter::default(), 2).await?;
    assert_eq!(page.len(), 2);
    let last = &page[1];
    let tail = reader
        .screenshot_page(
            lib,
            Filter {
                before: Some((last.captured_ms, &last.sha256)),
                ..Default::default()
            },
            2,
        )
        .await?;
    assert_eq!(tail.len(), 1);
    assert!(page.iter().all(|v| v.sha256 != tail[0].sha256));
    for scope in [
        Library {
            owner: user(),
            ..lib.clone()
        },
        Library {
            id: Uuid::new_v4(),
            ..lib.clone()
        },
    ] {
        assert!(reader
            .screenshot_page(&scope, Filter::default(), 10)
            .await?
            .is_empty());
    }
    let wrong = Library {
        workspace: Uuid::new_v4().to_string(),
        ..lib.clone()
    };
    assert!(reader
        .screenshot_page(&wrong, Filter::default(), 10)
        .await
        .is_err());
    assert_eq!(db.head(&lib.workspace).await?, rev);
    Ok(())
}
