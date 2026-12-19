use super::*;
use rusqlite::Connection;
use vrcx_0_sync_protocol::dataset::{DatasetKey, DatasetMutation, DatasetRow};

const OWNER: &str = "usr_test-nas";
const BIO:&str="INSERT INTO usrtestnas_feed_bio (created_at,user_id,bio,previous_bio) VALUES (?1,'usr_friend','new','old')";
const PROFILE: &str = "INSERT INTO dataset_sync_usrtestnas_profile_field_history
    (created_at,user_id,field,previous_value,value,prior_observed_at)
    VALUES(?1,'usr_friend','pronouns','a','b','2025-01-01T00:00:00Z')";

fn database(dir: &Path) -> Arc<DatabaseService> {
    Arc::new(DatabaseService::new(&dir.join("data.sqlite")).unwrap())
}

#[tokio::test]
async fn transactional_snapshot_matches_dataset_and_refuses_wrong_identity() {
    let dir = tempfile::tempdir().unwrap();
    let db = database(dir.path());
    let url = "postgres://127.0.0.1/vrcx_dataset_test_offline";
    let mut sync = CollectorSync::new(db.clone(), dir.path(), OWNER, url, false).unwrap();
    let sql = Connection::open(db.db_path()).unwrap();
    sql.execute(BIO, ["2025-01-01T00:00:00Z"]).unwrap();
    assert_eq!(sync.report().pending, 0);
    sync.queue.bind("space").unwrap();
    sync.set_role(true, 1).unwrap();
    let stamp = "2025-01-02T00:00:00Z";
    // Abort inside the outbox trigger as a failed disk write would do.
    sql.execute_batch(
        "CREATE TRIGGER fail_queue BEFORE INSERT ON dataset_sync_collect_queue
        BEGIN SELECT RAISE(ABORT,'no space'); END;",
    )
    .unwrap();
    assert!(sql.execute(BIO, [stamp]).is_err());
    assert_eq!(
        sql.query_row("SELECT count(*) FROM usrtestnas_feed_bio", [], |r| r
            .get::<_, i32>(0))
            .unwrap(),
        1
    );
    assert_eq!(sync.report().pending, 0);
    sql.execute_batch("DROP TRIGGER fail_queue;").unwrap();
    sql.execute(BIO, [stamp]).unwrap();
    sql.execute(PROFILE, [stamp]).unwrap();
    for kind in ["Friend", "Unfriend", "FriendRequest", "CancelFriendRequest"] {
        sql.execute(
            "INSERT INTO usrtestnas_friend_log_history (created_at,user_id,type,display_name)
          VALUES(?1,'usr_friend',?2,'Friend')",
            [stamp, kind],
        )
        .unwrap();
    }
    assert_eq!(sync.report().pending, 3);
    assert_eq!(sync.report().profile_pending, 1);
    let rows = dataset::scan(&db).unwrap();
    assert!(
        rows.unrecognized_tables.is_empty(),
        "{:?}",
        rows.unrecognized_tables
    );
    let sent = sync.queue.batch().unwrap();
    assert_eq!(sent.len(), 3);
    assert!(sent.iter().all(|m| rows.rows.contains(&m.row)));
    sql.execute("DELETE FROM usrtestnas_feed_bio", []).unwrap();
    assert_eq!(sync.queue.batch().unwrap(), sent);
    assert!(sync.queue.bind("other").is_err());
    assert!(sync.set_role(true, 3).is_err());
    drop(sync);
    assert!(CollectorSync::new(db.clone(), dir.path(), "usr_other", url, false).is_err());
    let wrong_triggers:i64=sql.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='trigger' AND tbl_name LIKE 'usrother_%'",
        [], |r| r.get(0)).unwrap();
    assert_eq!(wrong_triggers, 0);
    let mut restored = CollectorSync::new(db.clone(), dir.path(), OWNER, url, false).unwrap();
    assert_eq!(restored.queue.batch().unwrap(), sent);
    dataset::renew_profile_id(&db).unwrap();
    assert!(matches!(
        restored.tick(true, None).await,
        Err(CollectorError::Identity)
    ));
    assert_eq!(restored.report().pending, 3);
}

#[tokio::test]
#[ignore = "requires an empty isolated local PostgreSQL database"]
async fn resumption_receipts_revocation_competition_and_retirement() {
    let url = std::env::var("VRCX_DATASET_TEST_DATABASE_URL").unwrap();
    let options = collection::connection_url(&url).unwrap();
    assert_eq!(options.get_host(), "127.0.0.1");
    assert!(options
        .get_database()
        .is_some_and(|db| db.starts_with("vrcx_dataset_test")));
    let pool = collection::connection_pool(options.clone());
    let store = DatasetStore::new(pool.clone());
    assert!(store.probe().await.unwrap().is_none());
    let ws = store.initialize().await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let db = database(dir.path());
    let open =
        |profiles| CollectorSync::new(db.clone(), dir.path(), OWNER, &url, profiles).unwrap();
    let sql = Connection::open(db.db_path()).unwrap();
    let mut nas = open(true);
    let device = nas.queue.device.clone();
    let writer = || Writer::Collector {
        owner: OWNER,
        device: &device,
        generation: 1,
    };
    assert!(!nas.tick(false, None).await.unwrap().active);
    assert!(store
        .request_collection(&ws, OWNER, &device, 0, true)
        .await
        .is_err());
    nas.tick(true, None).await.unwrap();
    let other = tempfile::tempdir().unwrap();
    let mut rival =
        CollectorSync::new(database(other.path()), other.path(), OWNER, &url, false).unwrap();
    let (first, second) = tokio::join!(
        store.request_collection(&ws, OWNER, &device, 0, true),
        store.request_collection(&ws, OWNER, &device, 0, true)
    );
    assert_ne!(first.is_ok(), second.is_ok());
    assert!(nas.tick(true, None).await.unwrap().active);
    sqlx::query("UPDATE vrcx_sakura_dataset.collection_control SET seen_at=clock_timestamp()-interval '91 seconds'")
        .execute(&pool).await.unwrap();
    let stale = store.collection_controls(&ws).await.unwrap().remove(0);
    assert!(stale.managed && !stale.online);
    assert!(matches!(
        rival.tick(true, None).await,
        Err(CollectorError::Conflict)
    ));
    assert_eq!(store.head(&ws).await.unwrap(), 0);

    let broken = collection::connection_pool(options);
    broken.close().await;
    nas.store = DatasetStore::new(broken);
    assert!(nas.tick(true, None).await.is_err());
    for minute in [1, 2, 3] {
        sql.execute(BIO, [format!("2025-02-01T10:0{minute}:00Z")])
            .unwrap();
    }
    assert_eq!(nas.report().pending, 3);
    drop(nas);
    let mut nas = open(true);
    assert!(nas.active());
    let batch = nas.queue.batch().unwrap();
    assert_eq!(batch.len(), 3);
    assert!(store
        .push_as(
            &ws,
            &batch,
            Writer::Collector {
                owner: OWNER,
                device: &device,
                generation: 0
            }
        )
        .await
        .is_err());
    assert!(store
        .push_as(
            &ws,
            &batch,
            Writer::Collector {
                owner: OWNER,
                device: "rival",
                generation: 1
            }
        )
        .await
        .is_err());
    store.push_as(&ws, &batch, writer()).await.unwrap();
    drop(nas); // Response never made it into SQLite.
    let mut nas = open(true);
    assert_eq!(batch, nas.queue.batch().unwrap());
    assert_eq!(nas.tick(true, None).await.unwrap().pending, 0);
    let results = store.pull(&ws, 0, 10).await.unwrap();
    assert_eq!(results.len(), 3);
    assert!(results.iter().zip(&batch).all(|(r, m)| r.row == m.row));

    sql.execute(PROFILE, ["2025-02-02T10:00:00Z"]).unwrap();
    sql.execute(PROFILE, ["2025-02-03T10:00:00Z"]).unwrap();
    let profiles = nas.queue.batch().unwrap();
    store.push_as(&ws, &profiles[..1], writer()).await.unwrap();
    sql.execute(BIO, ["2025-02-04T10:00:00Z"]).unwrap();
    drop(nas);
    let mut nas = open(false);
    let report = nas.tick(true, None).await.unwrap();
    assert_eq!((report.pending, report.profile_pending), (0, 1));
    assert_eq!(store.head(&ws).await.unwrap(), 5);
    assert!(store.push_as(&ws, &profiles[1..], writer()).await.is_err());
    drop(nas);
    let mut nas = open(true);
    assert_eq!(nas.tick(true, None).await.unwrap().pending, 0);
    assert_eq!(store.head(&ws).await.unwrap(), 6);
    nas.tick(true, None).await.unwrap();
    sqlx::query("UPDATE vrcx_sakura_dataset.workspace SET current_revision=5")
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        nas.tick(true, None).await,
        Err(CollectorError::Identity)
    ));
    sqlx::query("UPDATE vrcx_sakura_dataset.workspace SET current_revision=6")
        .execute(&pool)
        .await
        .unwrap();
    // Cross an unrelated page and a confirmed deletion, then see the old row again.
    for page in 0..3 {
        let other_rows: Vec<_> = (0..100)
            .map(|n| {
                let id = format!("other-{page}-{n}");
                DatasetMutation {
                    operation_id: id.clone(),
                    source_id: None,
                    base_revision: 0,
                    row: DatasetRow {
                        key: DatasetKey {
                            table: "usrother_feed_gps".into(),
                            identity: id,
                        },
                        row: Some("{}".into()),
                    },
                }
            })
            .collect();
        store.push(&ws, &other_rows).await.unwrap();
    }
    store
        .request_collection(&ws, OWNER, &device, 1, false)
        .await
        .unwrap();
    assert!(!nas.tick(true, None).await.unwrap().active);
    assert!(store.push_as(&ws, &batch, writer()).await.is_err());
    let released = store.collection_controls(&ws).await.unwrap();
    assert_eq!((released[0].generation, released[0].cutoff), (2, 306));
    let mut deletion = batch[0].clone();
    deletion.operation_id = "explicit-removal".into();
    deletion.source_id = None;
    deletion.base_revision = 1;
    deletion.row.row = None;
    store
        .push_as(&ws, &[deletion], Writer::Desktop(&released))
        .await
        .unwrap();
    nas.tick(true, None).await.unwrap();
    store
        .request_collection(&ws, OWNER, &device, 2, true)
        .await
        .unwrap();
    assert!(nas.tick(true, None).await.unwrap().active);
    sql.execute(
        "UPDATE usrtestnas_feed_bio SET display_name='renamed' WHERE id=1",
        [],
    )
    .unwrap();
    assert_eq!(nas.tick(true, None).await.unwrap().pending, 0);
    assert_eq!(nas.queue.cursor, 307);
    assert_eq!(store.head(&ws).await.unwrap(), 307);
    assert!(!dataset::scan(&db)
        .unwrap()
        .rows
        .iter()
        .any(|r| r.key.table == "usrother_feed_gps"));
    store
        .request_collection(&ws, OWNER, &device, 3, false)
        .await
        .unwrap();
    assert!(!nas.tick(true, None).await.unwrap().active);
    let end = store.collection_controls(&ws).await.unwrap().remove(0);
    assert_eq!((end.generation, end.cutoff), (4, 307));

    // Unsent profile history must survive a whole handoff without blocking
    // standalone mode or granting permission to a later instance.
    drop(nas);
    let mut nas = open(false);
    nas.tick(true, None).await.unwrap();
    store
        .request_collection(&ws, OWNER, &device, 4, true)
        .await
        .unwrap();
    assert!(nas.tick(true, None).await.unwrap().active);
    sql.execute(PROFILE, ["2025-02-05T10:00:00Z"]).unwrap();
    store
        .request_collection(&ws, OWNER, &device, 5, false)
        .await
        .unwrap();
    assert!(!nas.tick(true, None).await.unwrap().active);
    nas.tick(true, None).await.unwrap();
    drop(nas);
    let mut nas = open(true);
    let idle = nas.tick(true, None).await.unwrap();
    assert_eq!((idle.pending, idle.profile_pending), (0, 1));
    store
        .request_collection(&ws, OWNER, &device, 6, true)
        .await
        .unwrap();
    assert_eq!(nas.tick(true, None).await.unwrap().pending, 0);
    assert_eq!(store.head(&ws).await.unwrap(), 308);
    sqlx::query("UPDATE vrcx_sakura_dataset.workspace SET current_revision=307")
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        nas.tick(true, None).await,
        Err(CollectorError::Identity)
    ));
    assert!(!nas.active());
    assert!(collection_mode::is_managed(&db, OWNER).unwrap());
}

#[tokio::test]
async fn collector_aligns_only_complete_unique_rosters_without_rewriting_history() {
    let dir = tempfile::tempdir().unwrap();
    let db = database(dir.path());
    let mut nas = CollectorSync::new(
        db.clone(),
        dir.path(),
        OWNER,
        "postgres://127.0.0.1/vrcx_dataset_test_offline",
        false,
    )
    .unwrap();
    nas.queue.bind("space").unwrap();
    nas.set_role(true, 1).unwrap();
    let sql = Connection::open(db.db_path()).unwrap();
    sql.execute_batch("INSERT INTO usrtestnas_friend_log_current VALUES ('usr_a','A','Known',77),('usr_b','B','Trusted',1);").unwrap();
    let number = || {
        sql.query_row(
            "SELECT friend_number FROM usrtestnas_friend_log_current WHERE user_id='usr_a'",
            [],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
    };
    for other in [("usr_b", 1), ("usr_c", 2), ("usr_b", 0)] {
        nas.queue
            .align_friend_numbers(&[("usr_a".into(), 1), (other.0.into(), other.1)])
            .unwrap();
        assert_eq!(number(), 77);
    }
    nas.queue
        .align_friend_numbers(&[("usr_a".into(), 1), ("usr_b".into(), 82)])
        .unwrap();
    assert_eq!(number(), 1);
    assert_eq!(nas.report().pending, 0);
}
