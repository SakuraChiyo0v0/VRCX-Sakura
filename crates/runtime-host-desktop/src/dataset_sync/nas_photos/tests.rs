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
    db.execute_batch("CREATE TABLE screenshot_files(path,scan_root,size_bytes,modified_at,width,height,world_id,world_name,captured_at_ms,metadata_json,error)").unwrap();
    let root = r"\\nas\photos";
    let user = "usr_00000000-0000-0000-0000-000000000001";
    let meta=json!({"room":"private","players":[{"id":user,"name":"private"},{"id":user},{"id":"private"}]}).to_string();
    for name in [
        r"2026-03\a.png",
        r"2026-13\b.png",
        r"2026-03\Stickers\c.png",
    ] {
        db.execute(
            "INSERT INTO screenshot_files VALUES(?1,?2,12,100,20,30,NULL,NULL,100,?3,NULL)",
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
