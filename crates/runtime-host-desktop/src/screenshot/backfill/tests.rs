use super::*;
use std::fs;
use vrcx_0_core::OwnerId;
use vrcx_0_media::screenshot_metadata::{get_screenshot_metadata, write_vrcx_metadata};
use vrcx_0_persistence::game_log::{
    self, GameLogJoinLeaveEntry, GameLogLocationEntry, GameLogWriteBatch,
};

#[test]
fn screenshot_backfill_scopes_history_and_isolates_failures() -> Result<()> {
    let dir = std::env::temp_dir().join(format!(
        "vrcx-backfill-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    let folder = dir.join("album");
    fs::create_dir_all(folder.join("nested"))?;
    let db = Arc::new(DatabaseService::new(&dir.join("db.sqlite3"))?);
    let shot = "VRChat_2026-11-03_00-19-11.674_2160x3840";
    let time = vrcx_0_core::screenshots::screenshot_capture_time(None, shot).unwrap();
    let start = chrono::DateTime::from_timestamp_millis(time - 3600000)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let location = "wrld_test:1";
    let batch = GameLogWriteBatch {
        locations: vec![GameLogLocationEntry {
            created_at: start.clone(),
            location: location.into(),
            world_id: "wrld_test".into(),
            world_name: "Test".into(),
            time: 3601000,
            group_name: String::new(),
        }],
        join_leave: vec![GameLogJoinLeaveEntry {
            created_at: start,
            event_type: "OnPlayerJoined".into(),
            display_name: "Me".into(),
            location: location.into(),
            user_id: "usr_me".into(),
            world_name: "Test".into(),
            time: 0,
        }],
        ..Default::default()
    };
    let owner = OwnerId::new("usr_me");
    game_log::write_batch(&db, &owner, &batch)?;
    for suffix in ["a", "b", "c", "other", "absent"] {
        let path = folder.join(format!("{shot}_{suffix}.png"));
        fs::write(
            &path,
            include_bytes!("../../../../../src-tauri/icons/32x32.png"),
        )?;
        if matches!(suffix, "other" | "absent") {
            let data =
                serde_json::json!({"application":"VRCX-0","author":{"id":format!("usr_{suffix}")}});
            assert!(write_vrcx_metadata(
                &data.to_string(),
                path.to_str().unwrap()
            ));
        }
    }
    fs::copy(
        folder.join(format!("{shot}_a.png")),
        folder.join("nested").join(format!("{shot}.png")),
    )?;
    let store = PersistenceGameStateStore::new(Arc::clone(&db));
    let plan = |include_subfolders, cancelled, on_progress: &dyn Fn(u32, u32)| {
        let mut accounts = store.screenshot_history_accounts()?;
        assert_eq!(accounts["usr_me"], "Me");
        accounts.insert("usr_other".into(), "Other".into());
        DesktopScreenshotRuntime::plan_backfill(
            &store,
            folder.clone(),
            include_subfolders,
            (&accounts, "usr_me"),
            None,
            &AtomicBool::new(cancelled),
            |p| on_progress(p.processed, p.total),
        )
    };
    assert_eq!(plan(true, false, &|_, _| {})?.unwrap().report.eligible, 4);
    assert!(plan(true, true, &|_, _| {})?.is_none());
    let scanned = std::cell::Cell::new((0, 0));
    let preview = plan(false, false, &|processed, total| {
        scanned.set((processed, total))
    })?
    .unwrap();
    assert_eq!(scanned.get(), (5, 5));
    assert_eq!(preview.report.eligible, 3);
    assert_eq!(preview.report.unknown_author, 1);
    assert_eq!(preview.report.no_history, 1);
    assert_eq!(
        preview
            .execute(&AtomicBool::new(true), |_| {}, |_| Ok(()))
            .remaining,
        3
    );
    let preview = plan(false, false, &|_, _| {})?.unwrap();
    fs::remove_file(&preview.files[0].0)?;
    let good = preview.files[1].0.clone();
    let progress = std::cell::RefCell::new(Vec::new());
    let result = preview.execute(
        &AtomicBool::new(false),
        |processed| progress.borrow_mut().push(processed),
        |_| Ok(()),
    );
    assert_eq!(*progress.borrow(), vec![1, 2, 3]);
    assert_eq!((result.failed, result.written, result.remaining), (1, 2, 0));
    let saved = get_screenshot_metadata(good.to_str().unwrap()).unwrap();
    assert_eq!(saved.author.id, "usr_me");
    assert_eq!(saved.players.len(), 1);
    assert_eq!(saved.inferred_from_history, Some(true));
    assert_eq!(
        plan(false, false, &|_, _| {})?.unwrap().report.has_players,
        2
    );
    // The indexed preview must work even with the entire photo tree offline.
    let cache = MetadataCacheDb::new(&dir.join("index.sqlite3"))?;
    let root = folder.to_str().unwrap();
    let nested = folder.join("nested").join(format!("{shot}.png"));
    let pending = folder.join(format!("{shot}_pending.png"));
    let changed = folder.join(format!("{shot}_changed.png"));
    fs::copy(&nested, &pending)?;
    fs::copy(&nested, &changed)?;
    let entries = [&pending, &changed, &nested, &good].map(|path| {
        screenshot::screenshot_library_entry_from_path(root, path, &fs::metadata(path).unwrap())
            .unwrap()
    });
    cache.replace_library_entries(root, &HashSet::new(), &entries, false)?;
    let accounts = store.screenshot_history_accounts()?;
    let events = std::cell::RefCell::new(Vec::new());
    let indexed = |selected: &Path, recursive, stop: &AtomicBool| {
        events.borrow_mut().clear();
        DesktopScreenshotRuntime::plan_backfill(
            &store,
            selected.to_owned(),
            recursive,
            (&accounts, "usr_me"),
            Some((&cache, root)),
            stop,
            |p| events.borrow_mut().push((p.phase, p.processed, p.total)),
        )
    };
    let stop = AtomicBool::new(false);
    let offline = dir.join("offline");
    fs::rename(&folder, &offline)?;
    assert!(indexed(&folder, true, &AtomicBool::new(true))?.is_none());
    let all = indexed(&folder, true, &stop)?.unwrap();
    assert!(all.report.indexed);
    assert_eq!(
        (
            all.report.eligible,
            all.report.has_players,
            all.report.damaged
        ),
        (3, 1, 0)
    );
    assert_eq!(events.borrow().first(), Some(&(Phase::Index, 0, 0)));
    assert_eq!(events.borrow().last(), Some(&(Phase::Matching, 4, 4)));
    assert!(!events.borrow().iter().any(|e| e.0 == Phase::Scanning));
    assert_eq!(
        indexed(&folder.join("nested"), false, &stop)?
            .unwrap()
            .report
            .eligible,
        1
    );
    let preview = indexed(&folder, false, &stop)?.unwrap();
    assert_eq!(preview.report.eligible, 2);
    fs::rename(&offline, &folder)?;
    // Replace one with a different valid PNG, still without a player list.
    let edited = r#"{"application":"VRCX","author":{"id":"usr_me"},"world":{"id":"wrld_test"}}"#;
    assert!(write_vrcx_metadata(edited, changed.to_str().unwrap()));
    let before = fs::read(&changed)?;
    let result = preview.execute(
        &stop,
        |_| {},
        |path| refresh_entry(&cache, root, path).map_err(Into::into),
    );
    assert_eq!(
        (result.written, result.failed, result.refresh_failed),
        (1, 1, false)
    );
    assert_eq!(fs::read(&changed)?, before);
    assert_eq!(
        indexed(&folder, false, &stop)?.unwrap().report.has_players,
        2
    );
    // A previously prepared plan must not overwrite the now populated PNG.
    let saved_bytes = fs::read(&pending)?;
    let repeated = all.execute(&stop, |_| {}, |_| Ok(()));
    assert_eq!((repeated.written, repeated.failed), (1, 2));
    assert_eq!(fs::read(&pending)?, saved_bytes);
    let other = folder.join("unindexed");
    fs::create_dir(&other)?;
    fs::copy(&pending, other.join("copy.png"))?;
    let fallback = indexed(&other, true, &stop)?.unwrap();
    assert!(!fallback.report.indexed);
    assert_eq!(fallback.report.has_players, 1);
    assert!(events.borrow().contains(&(Phase::Scanning, 1, 0)));
    drop(cache);
    drop(store);
    drop(db);
    let _ = fs::remove_dir_all(dir);
    Ok(())
}

#[test]
fn screenshot_backfill_rejects_outside_rows_and_invalid_metadata() -> Result<()> {
    use vrcx_0_outbound_adapters::screenshots::index_cache::ScreenshotLibraryEntry;
    let dir = tempfile::tempdir()?;
    let cache = MetadataCacheDb::new(&dir.path().join("index.db"))?;
    let folder = dir.path().join("album");
    let root = folder.to_str().unwrap();
    let rows = [
        "album/a.png",
        "album-extra/b.png",
        "album/../elsewhere/c.png",
        "album/sub/d.png",
    ]
    .map(|tail| ScreenshotLibraryEntry {
        path: dir.path().join(tail).to_string_lossy().into_owned(),
        scan_root: root.into(),
        folder_path: root.into(),
        file_name: "a.png".into(),
        size_bytes: 123,
        modified_at: 456,
        created_at: None,
        width: None,
        height: None,
        world_id: None,
        world_name: None,
        captured_at: None,
        captured_at_ms: 123456,
        metadata_json: Some("bad JSON".into()),
        error: None,
    });
    cache.replace_library_entries(root, &HashSet::new(), &rows, false)?;
    let stop = AtomicBool::new(false);
    let direct = indexed_files(&cache, root, &folder, false, &stop)?;
    assert_eq!(direct.len(), 1);
    assert_eq!(indexed_files(&cache, root, &folder, true, &stop)?.len(), 2);
    let (path, row) = &direct[0];
    assert!(matches!(
        Photo::inspect(path, row.as_ref(), &folder),
        Err(Skip::Damaged)
    ));
    fs::create_dir(&folder)?;
    fs::write(
        path,
        include_bytes!("../../../../../src-tauri/icons/32x32.png"),
    )?;
    assert!(matches!(
        Photo::inspect(path, row.as_ref(), &folder),
        Err(Skip::MissingTime)
    ));
    let mut shared = rows[0].clone();
    shared.modified_at += 1;
    shared.metadata_json = Some(
        serde_json::json!({
            "timestamp":"2026-12-01T12:00:00Z","author":{"id":"usr_a"},"world":{"id":"wrld_1:123"}
        })
        .to_string(),
    );
    cache.merge_nas_entries(root, &[shared], &HashSet::new())?;
    let shared = indexed_files(&cache, root, &folder, false, &stop)?;
    let photo = Photo::inspect(path, shared[0].1.as_ref(), &folder).unwrap();
    assert_eq!(
        (photo.author_id.as_str(), photo.world_id.as_str()),
        ("usr_a", "wrld_1")
    );
    Ok(())
}
