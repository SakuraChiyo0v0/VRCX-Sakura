use super::*;
#[test]
fn paused_binding_cannot_publish() {
    let temp = tempfile::tempdir().unwrap();
    let mut j = Journal::open(&temp.path().join("dataset-sync-state.sqlite3")).unwrap();
    j.bind(
        "space",
        "profile",
        "opaque",
        super::super::DatasetUploads::default(),
        &Default::default(),
    )
    .unwrap();
    assert!(binding(temp.path()).is_ok());
    j.pause(true).unwrap();
    assert!(binding(temp.path()).is_err());
}
#[test]
fn index_only_direct_month_children_and_allowlisted_fields() {
    let temp = tempfile::tempdir().unwrap();
    let db = Connection::open(temp.path().join("metadataCache.db")).unwrap();
    db.execute_batch("CREATE TABLE screenshot_files(path,scan_root,size_bytes,modified_at,width,height,world_id,world_name,captured_at_ms,metadata_json,error,index_version)").unwrap();
    let root = r"\\nas\photos";
    let user = "usr_00000000-0000-0000-0000-000000000001";
    let meta=json!({"room":"private","players":[{"id":user,"name":"private"},{"id":user},{"id":"private"}]}).to_string();
    for name in [
        r"2026-03\a.png",
        r"2026-13\b.png",
        r"2026-03\Stickers\c.png",
    ] {
        db.execute(
            "INSERT INTO screenshot_files VALUES(?1,?2,12,100,20,30,NULL,NULL,100,?3,NULL,3)",
            [&format!(r"{root}\{name}"), root, &meta],
        )
        .unwrap();
    }
    let cache = cached(temp.path(), root).unwrap();
    assert_eq!(cache.len(), 1);
    let path = "2026-03/a.png";
    let row = record(path, &cache[path]);
    assert_eq!(row["player_ids"], json!([user]));
    assert!(!row.to_string().contains("private"));
    assert!(!row.to_string().contains("nas"));
    assert!(source(r"\\nas\photos\..").is_err());
}

#[tokio::test]
#[ignore = "requires a new sakura_lab_nas_* DB and synthetic NAS archive"]
async fn nas_arrival_without_game_log() {
    use super::super::{
        connection::dataset_connection_options, tests::new_profile, DatasetUploads,
    };
    use vrcx_0_persistence::screenshot_cache::MetadataCacheDb;
    use vrcx_0_sync_postgres::dataset::collection::connection_pool;
    let lab = std::env::var("VRCX_NAS_TEST_DB").unwrap();
    assert!(
        lab.starts_with("sakura_lab_nas_")
            && lab.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    );
    let base = std::path::PathBuf::from(std::env::var_os("VRCX_NAS_TEST_PROFILE").unwrap());
    let folder = std::env::var("VRCX_NAS_TEST_ROOT").unwrap();
    assert!(folder.starts_with(r"\\") && folder.contains(r"\Sakura-Test-"));
    let fixtures: Vec<_> = fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png") && p.file_stem().unwrap().len() == 64)
        .take(2)
        .collect();
    assert_eq!(fixtures.len(), 2);
    let dir = tempfile::Builder::new()
        .prefix("nas-increment-")
        .tempdir_in(&folder)
        .unwrap();
    let root = dir.path().to_str().unwrap();
    let month = dir.path().join("2026-12");
    fs::create_dir(&month).unwrap();
    fs::copy(&fixtures[0], month.join("initial.png")).unwrap();
    vrcx_0_persistence::secrets::init_secrets(
        vrcx_0_platform::machine_key::derive_secrets_key(),
        false,
    );
    let params = open_connection_parameters(&binding(&base).unwrap().connection).unwrap();
    let (opts, _) = dataset_connection_options(&serde_json::from_str(&params).unwrap()).unwrap();
    let pool = connection_pool(opts.database(&lab));
    let actual: String = sqlx::query_scalar("SELECT current_database()")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(actual, lab);
    let store = DatasetStore::new(pool.clone());
    assert!(store.probe().await.unwrap().is_none());
    let workspace = store.initialize().await.unwrap();
    let temp = tempfile::tempdir().unwrap();
    let (_, runtime) = new_profile(temp.path());
    let _cache = MetadataCacheDb::new(&temp.path().join("metadataCache.db")).unwrap();
    let profile = runtime.db.ensure_profile_id().unwrap();
    let mut journal = Journal::open(&runtime.journal_path).unwrap();
    journal
        .bind(
            &workspace,
            &profile,
            "lab",
            DatasetUploads::default(),
            &Default::default(),
        )
        .unwrap();
    *runtime.remote.write().unwrap() = Some(Remote {
        backend: std::sync::Arc::new(store.clone()),
        target: "lab".into(),
    });
    let initial = publish(
        temp.path(),
        root,
        &binding(temp.path()).unwrap(),
        &store,
        true,
        true,
        || true,
    )
    .await
    .unwrap();
    assert_eq!(initial.written, 1);
    let tick = || runtime.tick_existing_root(root, || true);
    assert_eq!(tick().await.unwrap().written, 0);
    println!("baseline=1; local cache empty; starting 30s polling");
    let ((), report) = tokio::join!(
        async {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            fs::copy(&fixtures[1], month.join("arrival.png")).unwrap();
        },
        async {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            tick().await.unwrap()
        }
    );
    println!("arrival {report:?}");
    assert_eq!(report.written, 1);
    let rows:Vec<(String,i64,String)>=sqlx::query_as("SELECT relative_path,bytes,metadata_status FROM vrcx_sakura_dataset.nas_photo_metadata ORDER BY relative_path").fetch_all(&pool).await.unwrap();
    println!("readback {rows:?}");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, "2026-12/arrival.png");
    assert_eq!(rows[0].1 as u64, fs::metadata(&fixtures[1]).unwrap().len());
    assert_eq!(tick().await.unwrap().written, 0);
    for (fixture, name) in fixtures.iter().zip(["initial.png", "arrival.png"]) {
        assert_eq!(
            fs::read(fixture).unwrap(),
            fs::read(month.join(name)).unwrap()
        );
    }
    assert_eq!(fs::read_dir(&month).unwrap().count(), 2);
    println!("repeat=0; both test images byte-identical");
    pool.close().await;
    dir.close().unwrap();
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "requires isolated local PostgreSQL and a temporary UNC test share"]
async fn two_profiles_share_one_directory_check() {
    use super::super::{tests::new_profile, DatasetUploads};
    use vrcx_0_sync_postgres::dataset::collection::connection_pool;
    let port = std::env::var("VRCX_NAS_TEST_PORT")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let opts = sqlx::postgres::PgConnectOptions::new()
        .host("127.0.0.1")
        .port(port)
        .username("sakura_lab")
        .database("postgres");
    let admin = connection_pool(opts.clone());
    let name = "sakura_lab_nas_index";
    sqlx::raw_sql("CREATE DATABASE sakura_lab_nas_index")
        .execute(&admin)
        .await
        .unwrap();
    let pool = connection_pool(opts.database(name));
    let store = DatasetStore::new(pool.clone());
    let workspace = store.initialize().await.unwrap();
    let share = std::env::var("VRCX_NAS_TEST_ROOT").unwrap();
    assert!(share.starts_with(r"\\localhost\") && share.ends_with(r"\Sakura-Test-NAS"));
    let folder = tempfile::tempdir_in(share).unwrap();
    let root = folder.path().to_str().unwrap();
    let key = source(root).unwrap();
    let device = || {
        let temp = tempfile::tempdir().unwrap();
        let (_, runtime) = new_profile(temp.path());
        let cache = MetadataCacheDb::new(&temp.path().join("metadataCache.db")).unwrap();
        let profile = runtime.db.ensure_profile_id().unwrap();
        let mut j = Journal::open(&runtime.journal_path).unwrap();
        j.bind(
            &workspace,
            &profile,
            "lab",
            DatasetUploads::default(),
            &Default::default(),
        )
        .unwrap();
        *runtime.remote.write().unwrap() = Some(Remote {
            backend: std::sync::Arc::new(store.clone()),
            target: "lab".into(),
        });
        (temp, runtime, cache, j)
    };
    let (base, writer, cache, _) = device();
    let (_other, reader, local, j) = device();
    let read = || reader.read_nas_index(root, &local, false, || true);
    assert!(read().await.unwrap().is_none());
    let month = folder.path().join("2026-12");
    fs::create_dir(&month).unwrap();
    let first = month.join("one.png");
    let png: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4,
        0, 0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 100, 248, 15, 0, 1, 5,
        1, 1, 39, 24, 227, 102, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    fs::write(&first, png).unwrap();
    let report = publish(
        base.path(),
        root,
        &binding(base.path()).unwrap(),
        &store,
        true,
        true,
        || true,
    )
    .await
    .unwrap();
    assert_eq!(report.written, 1);
    assert_eq!(read().await.unwrap().unwrap().changed, 1);
    assert_eq!(read().await.unwrap().unwrap().changed, 0);
    assert!(reader
        .read_nas_index(root, &local, true, || true)
        .await
        .unwrap()
        .is_none());
    assert!(reader
        .read_nas_index(r"\\localhost\another", &local, false, || true)
        .await
        .unwrap()
        .is_none());
    j.pause(true).unwrap();
    assert!(read().await.unwrap().is_none());
    j.pause(false).unwrap();
    let check = store
        .begin_nas_check(&workspace, &key)
        .await
        .unwrap()
        .unwrap();
    assert!(store
        .begin_nas_check(&workspace, &key)
        .await
        .unwrap()
        .is_none());
    drop(check);
    let tick = || writer.tick_existing_root(root, || true);
    assert_eq!(tick().await.unwrap().inspected, 0);
    assert!(store
        .begin_nas_check(&workspace, &key)
        .await
        .unwrap()
        .is_none());
    // Advance the shared poll interval without sleeping for two worker cycles.
    let next_poll = || {
        sqlx::query(
            "UPDATE vrcx_sakura_dataset.nas_photo_scan SET checked_at=now()-interval '30 seconds'",
        )
        .execute(&pool)
    };
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    fs::write(month.join("two.png"), png).unwrap();
    next_poll().await.unwrap();
    assert_eq!(tick().await.unwrap().written, 1);
    assert_eq!(
        reader
            .tick_existing_root(root, || true)
            .await
            .unwrap()
            .inspected,
        0
    );
    let update = reader
        .read_nas_index(root, &local, true, || true)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(update.changed, 1);
    assert_eq!(local.library_file_states(root).len(), 2);
    assert_eq!(
        local
            .list_screenshot_folder_images_for_root(root, month.to_str().unwrap())
            .unwrap()
            .len(),
        2
    );
    let another_month = folder.path().join("2027-01");
    fs::create_dir(&another_month).unwrap();
    fs::write(another_month.join("three.png"), png).unwrap();
    next_poll().await.unwrap();
    assert_eq!(tick().await.unwrap().written, 1);
    let delta = reader
        .read_nas_index(root, &local, true, || true)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((delta.changed, delta.skipped), (1, 0));
    assert_eq!(local.library_file_states(root).len(), 3);
    fs::remove_file(&first).unwrap();
    next_poll().await.unwrap();
    tick().await.unwrap();
    assert_eq!(read().await.unwrap().unwrap().deleted, 1);
    assert_eq!(store.nas_photo_count(&workspace, &key).await.unwrap(), 3);
    assert_eq!(fs::read(month.join("two.png")).unwrap(), png);
    assert!(cache.library_file_states(root).is_empty());
    pool.close().await;
    sqlx::raw_sql("DROP DATABASE sakura_lab_nas_index")
        .execute(&admin)
        .await
        .unwrap();
}
