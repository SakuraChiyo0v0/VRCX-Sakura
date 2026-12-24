use super::*;
use vrcx_0_contracts::feed_live::FeedLiveEntry;
use vrcx_0_core::OwnerId;
use vrcx_0_persistence::realtime::{write_realtime_batch, RealtimePersistenceBatch};
use vrcx_0_sync_postgres::dataset::collection::{Heartbeat, Writer};
use vrcx_0_sync_protocol::dataset::{collection::StandbyScope, DatasetPushResult};

fn visible(db: &DatabaseService) -> usize {
    let request =
        serde_json::from_value(serde_json::json!({"userId": OWNER, "maxRows": 2000})).unwrap();
    vrcx_0_persistence::feed::feed_latest_query(db, request, vec![], 0, true)
        .unwrap()
        .rows
        .len()
}

fn observe(db: &DatabaseService, time: &str, from: &str, to: &str) {
    write_realtime_batch(
        db,
        &OwnerId::new(OWNER),
        &RealtimePersistenceBatch {
            feed_entries: vec![FeedLiveEntry::Gps {
                created_at: time.into(),
                user_id: "usr_friend".into(),
                display_name: "Friend".into(),
                location: to.into(),
                previous_location: from.into(),
                world_name: "Test".into(),
                group_name: String::new(),
                time: 30,
                world_id: None,
                display_location: None,
                owner_user_id: String::new(),
            }],
            ..Default::default()
        },
    )
    .unwrap();
}

async fn disconnect(desktop: &DatasetSyncRuntime, url: &str) {
    // No production network or service changes. A closed pool fails before
    // controls are fetched, just like an inaccessible PostgreSQL endpoint.
    let pool = connection_pool(connection_url(url).unwrap());
    pool.close().await;
    *desktop.remote.write().unwrap() = Some(Remote {
        backend: Arc::new(DatasetStore::new(pool)),
        target: "offline".into(),
    });
    assert!(matches!(
        desktop.sync_now().await.unwrap().phase,
        DatasetPhase::Error
    ));
}

fn fresh_store() -> (String, DatasetStore) {
    let url = std::env::var("VRCX_DATASET_DATABASE_URL").unwrap();
    let options = connection_url(&url).unwrap();
    assert_eq!(options.get_host(), "127.0.0.1");
    assert!(options
        .get_database()
        .unwrap()
        .starts_with("vrcx_dataset_desktop_test"));
    secrets::init_secrets(Some([82; 32]), false);
    let store = DatasetStore::new(connection_pool(options));
    (url, store)
}

#[tokio::test]
#[ignore = "requires a fresh isolated PostgreSQL test database on localhost"]
async fn healthy_collector_does_not_receive_desktop_roster_replay_after_sleep() {
    let (url, store) = fresh_store();
    let (dir, n) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (db, desktop) = new_profile(dir.path());
    let (nas_db, _) = new_profile(n.path());
    vrcx_0_persistence::realtime::ensure_realtime_tables(&db, "usrSyncfixture").unwrap();
    enroll(&desktop, &url).await;
    let workspace = store.probe().await.unwrap().unwrap();
    let mut nas = CollectorSync::new(nas_db, n.path(), OWNER, &url, false).unwrap();
    nas.tick(true, None).await.unwrap();
    let status = desktop.collector_status(OWNER, false).await.unwrap();
    desktop
        .switch_collector(request(status, true), || true)
        .await
        .unwrap();
    assert!(nas.tick(true, None).await.unwrap().active);
    settle(&desktop).await;

    // Simulate an uninterrupted NAS run while the desktop slept for 11 hours.
    let pool = connection_pool(connection_url(&url).unwrap());
    sqlx::query(
        "UPDATE vrcx_sakura_dataset.collection_control SET coverage_start=coverage_start-43200",
    )
    .execute(&pool)
    .await
    .unwrap();
    open(dir.path())
        .execute(
            "UPDATE dataset_sync_standby_source SET heartbeat=heartbeat-39600",
            [],
        )
        .unwrap();
    nas.tick(true, None).await.unwrap();
    let head = store.head(&workspace).await.unwrap();
    write_realtime_batch(
        &db,
        &OwnerId::new(OWNER),
        &RealtimePersistenceBatch {
            friend_log_upserts: vec![vrcx_0_contracts::realtime::FriendLogUpsert {
                target_user_id: "usr_friend".into(),
                display_name: "New".into(),
                trust_level: "Known".into(),
                friend_number: 1,
                created_at: "2026-12-18T11:59:42Z".into(),
                force_history: false,
            }],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(
        desktop
            .collector_status(OWNER, false)
            .await
            .unwrap()
            .local_buffered,
        1
    );
    settle(&desktop).await;
    // The current roster still syncs. It must not generate a second history entry.
    let rows = store.pull(&workspace, head, 128).await.unwrap();
    assert_eq!(
        rows.iter()
            .map(|r| r.row.key.table.as_str())
            .collect::<Vec<_>>(),
        ["usrSyncfixture_friend_log_current"]
    );
    let status = desktop.collector_status(OWNER, false).await.unwrap();
    assert_eq!((status.local_pending, status.local_recovered), (0, 0));
    // Desktop numbering arrives before the collector finishes loading its
    // own roster. Even without a new cloud revision, adopt it by stable ID.
    nas.tick(true, None).await.unwrap();
    let collector = open(n.path());
    collector.execute("INSERT INTO usrSyncfixture_friend_log_current VALUES ('usr_friend','NAS','Trusted',77)", []).unwrap();
    nas.tick(true, None).await.unwrap();
    let aligned: (i64,String) = collector.query_row("SELECT friend_number,display_name FROM usrSyncfixture_friend_log_current WHERE user_id='usr_friend'", [], |r| Ok((r.get(0)?,r.get(1)?))).unwrap();
    assert_eq!(aligned, (1, "NAS".into()));
    assert_eq!(nas.report().pending, 0);
    // Old binaries don't stamp coverage. Their next heartbeat invalidates it.
    sqlx::query(
        "UPDATE vrcx_sakura_dataset.collection_control SET seen_at=seen_at+interval '1 second'",
    )
    .execute(&pool)
    .await
    .unwrap();
    assert!(store.collection_controls(&workspace).await.unwrap()[0]
        .continuous_since
        .is_none());
}

#[tokio::test]
#[ignore = "requires a fresh isolated PostgreSQL test database on localhost"]
async fn standby_power_loss_two_desktops_restart_and_lost_receipt() {
    let (url, store) = fresh_store();
    assert!(store.probe().await.unwrap().is_none());
    let (a, b, n) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let (left_db, left) = new_profile(a.path());
    let (right_db, right) = new_profile(b.path());
    let (nas_db, _) = new_profile(n.path());
    for db in [&left_db, &right_db] {
        vrcx_0_persistence::realtime::ensure_realtime_tables(db, "usrSyncfixture").unwrap();
    }
    enroll(&left, &url).await;
    enroll(&right, &url).await;
    let workspace = store.probe().await.unwrap().unwrap();
    let start = || CollectorSync::new(nas_db.clone(), n.path(), OWNER, &url, false).unwrap();
    let mut nas = start();
    nas.tick(true, None).await.unwrap();
    let status = left.collector_status(OWNER, false).await.unwrap();
    left.switch_collector(request(status, true), || true)
        .await
        .unwrap();
    assert!(nas.tick(true, None).await.unwrap().active);
    settle(&left).await;
    settle(&right).await;

    // A pre-upgrade profile: only the old persisted binding and managed bit
    // exist. Restart while the NAS is down, without a network query.
    drop(right);
    drop(right_db);
    open(b.path())
        .execute_batch(
            "DROP TABLE dataset_sync_standby_queue;
        DROP TABLE dataset_sync_standby_source;",
        )
        .unwrap();
    let (right_db, right) = new_profile(b.path());
    let head = store.head(&workspace).await.unwrap();
    let nas_sql = open(n.path());
    friend_location(&nas_sql, "2026-12-01T01:02:00Z");
    assert_eq!(nas.report().pending, 1);
    drop(nas);

    // Both desktops see the already-recorded edge before the heartbeat expires.
    for db in [&left_db, &right_db] {
        observe(db, "2026-12-01T01:02:01Z", "wrld_test:1", "wrld_test:2");
    }
    for desktop in [&left, &right] {
        disconnect(desktop, &url).await;
        let s = desktop.collector_status(OWNER, false).await.unwrap();
        assert!(s.local_standby && s.managed && !s.online);
        assert_eq!((s.local_buffered, s.local_pending), (1, 1));
        desktop
            .sync_health
            .record_failure("realtimeFriends", "test write failure");
        let failed = desktop.collector_status(OWNER, false).await.unwrap();
        assert!(!failed.local_standby && failed.managed);
        assert_eq!(failed.local_buffered, 1);
        desktop.sync_health.record(
            "realtimeFriends",
            vrcx_0_application_core::RuntimeOperationStatus::Persisted,
            "test recovery",
            0,
        );
        assert!(
            desktop
                .collector_status(OWNER, false)
                .await
                .unwrap()
                .local_standby
        );
    }
    // Two copies with different receipt times, then one observation per device.
    observe(
        &left_db,
        "2026-12-01T01:03:00Z",
        "wrld_test:2",
        "wrld_test:3",
    );
    observe(
        &right_db,
        "2026-12-01T01:03:02Z",
        "wrld_test:2",
        "wrld_test:3",
    );
    observe(
        &left_db,
        "2026-12-01T01:04:00Z",
        "wrld_test:3",
        "wrld_test:4",
    );
    observe(
        &right_db,
        "2026-12-01T01:05:00Z",
        "wrld_test:4",
        "wrld_test:5",
    );
    assert_eq!(count(&open(a.path()), TEST_FEED), 0);
    assert_eq!(count(&open(b.path()), TEST_FEED), 0);
    assert_eq!(visible(&left_db), 3);
    assert_eq!(visible(&right_db), 3);
    drop(left);
    drop(left_db);
    let (left_db, left) = new_profile(a.path());
    assert_eq!(visible(&left_db), 3);
    *right.remote.write().unwrap() = None;

    let control = store
        .collection_controls(&workspace)
        .await
        .unwrap()
        .pop()
        .unwrap();
    let scope = StandbyScope {
        workspace: workspace.clone(),
        owner: OWNER.into(),
        profile_id: left.db.profile_id().unwrap().unwrap(),
        generation: control.generation,
        device: control.device.clone(),
    };
    // A short outage is particularly dangerous: the pre-outage heartbeat
    // still claims ready/zero pending before the NAS process can reconnect.
    settle(&left).await;
    settle(&left).await;
    assert_eq!(store.head(&workspace).await.unwrap(), head);
    assert_eq!(
        left.collector_status(OWNER, false)
            .await
            .unwrap()
            .local_pending,
        3
    );
    // PostgreSQL comes back first. Do not race a pending collector upload.
    store
        .heartbeat(
            &workspace,
            Heartbeat {
                continuing: false,
                owner: OWNER,
                device: &scope.device,
                ready: true,
                profiles: false,
                pending: 1,
                last_upload: None,
                gap: None,
            },
        )
        .await
        .unwrap();
    settle(&left).await;
    assert_eq!(store.head(&workspace).await.unwrap(), head);
    assert_eq!(
        left.collector_status(OWNER, false)
            .await
            .unwrap()
            .local_pending,
        3
    );
    let mut nas = start();
    let gap = "2026-12-01T01:02:00Z / 2026-12-01T01:06:00Z".to_string();
    assert_eq!(nas.tick(true, Some(gap.clone())).await.unwrap().pending, 0);

    // Only the confirmed collection gap makes these observations uploadable.
    let pulse = store
        .collection_controls(&workspace)
        .await
        .unwrap()
        .remove(0);
    assert!(left
        .db
        .checkpoint_standby(
            &scope,
            chrono::DateTime::parse_from_rfc3339(&pulse.heartbeat)
                .unwrap()
                .timestamp(),
            pulse.gap.as_deref(),
            false,
            pulse.continuous_since
        )
        .unwrap());

    // Lose the local ACK after a real commit, then retry with the same id.
    let submissions = left.db.standby_batch(&scope).unwrap();
    let last = submissions.last().unwrap();
    let commit = |s| {
        store.push_as(
            &workspace,
            std::slice::from_ref(last),
            Writer::Recovery(s, None),
        )
    };
    let mut wrong = scope.clone();
    wrong.device = "another-NAS".into();
    assert!(commit(&wrong).await.is_err());
    let mut deletion = last.clone();
    deletion.row.row = None;
    assert!(store
        .push_as(&workspace, &[deletion], Writer::Recovery(&scope, None))
        .await
        .is_err());
    let receipt = commit(&scope).await.unwrap();
    assert!(matches!(&receipt[0], DatasetPushResult::Applied(_)));
    assert_eq!(receipt, commit(&scope).await.unwrap());

    // Exercise a real server commit followed by an interrupted local pull.
    // Acknowledging during upload would now leave the user with an empty feed.
    let local = open(a.path());
    local
        .execute_batch(
            "CREATE TRIGGER fail_pull BEFORE INSERT ON usrSyncfixture_feed_gps
        BEGIN SELECT RAISE(ABORT,'injected pull failure'); END;",
        )
        .unwrap();
    let (interrupted, _) = tokio::join!(left.sync_now(), settle(&right));
    assert!(interrupted.unwrap().last_error.is_some());
    assert_eq!(left.db.standby_batch(&scope).unwrap(), submissions);
    assert_eq!(visible(&left_db), 3);
    local.execute_batch("DROP TRIGGER fail_pull").unwrap();
    drop(local);
    settle(&left).await;
    settle(&right).await;
    let mut added = 0;
    for (desktop, path) in [(&left, a.path()), (&right, b.path())] {
        let status = desktop.collector_status(OWNER, false).await.unwrap();
        assert!(status.managed && status.local_standby);
        assert_eq!(
            (
                status.local_buffered,
                status.local_pending,
                status.local_isolated
            ),
            (0, 0, 0)
        );
        added += status.local_recovered;
        assert_eq!(count(&open(path), TEST_FEED), 4);
    }
    assert_eq!(added, 3);
    assert_eq!(visible(&left_db), 4);
    assert_eq!(visible(&right_db), 4);
    let remote = store.pull(&workspace, head, 128).await.unwrap();
    let events: Vec<_> = remote
        .iter()
        .filter(|r| r.row.key.table == TEST_FEED)
        .collect();
    assert_eq!(events.len(), 4);
    // Neither a local duration nor a different timestamp replaces the NAS row.
    let payload: serde_json::Value =
        serde_json::from_str(events[0].row.row.as_ref().unwrap()).unwrap();
    assert_eq!(payload["time"], 0);
    assert_eq!(payload["created_at"], "2026-12-01T01:02:00Z");

    // A new assignment must not accept the previous queue or its receipts.
    store
        .request_collection(&workspace, OWNER, &scope.device, scope.generation, false)
        .await
        .unwrap();
    assert!(commit(&scope).await.is_err());
    nas.tick(true, Some(gap.clone())).await.unwrap();
    let releasing = left.collector_status(OWNER, false).await.unwrap();
    assert!(releasing.managed && releasing.releasing && releasing.local_standby);
    settle(&left).await;
    let status = left.collector_status(OWNER, false).await.unwrap();
    assert!(!status.local_standby && !status.managed);
    left.switch_collector(request(status, true), || true)
        .await
        .unwrap();
    nas.tick(true, Some(gap)).await.unwrap();
    assert!(commit(&scope).await.is_err());
}

#[tokio::test]
#[ignore = "requires a fresh isolated PostgreSQL test database on localhost"]
async fn standby_drains_large_queue_without_reviving_deletions_or_folding_returns() {
    let (url, store) = fresh_store();
    assert!(store.probe().await.unwrap().is_none());
    let dir = tempfile::tempdir().unwrap();
    let (db, desktop) = new_profile(dir.path());
    vrcx_0_persistence::realtime::ensure_realtime_tables(&db, "usrSyncfixture").unwrap();
    enroll(&desktop, &url).await;
    let workspace = store.probe().await.unwrap().unwrap();

    // A removed observation from another device must stay removed even
    // when our copy has a slightly different timestamp and a different key.
    let other = tempfile::tempdir().unwrap();
    let (seed, _) = new_profile(other.path());
    observe(&seed, "2026-12-01T01:02:00Z", "wrld_test:1", "wrld_test:2");
    let mut change = DatasetMutation {
        operation_id: uuid::Uuid::new_v4().to_string(),
        source_id: Some("original-device".into()),
        base_revision: 0,
        row: dataset::scan(&seed)
            .unwrap()
            .rows
            .into_iter()
            .find(|row| row.key.table == TEST_FEED)
            .unwrap(),
    };
    let inserted = store
        .push(&workspace, std::slice::from_ref(&change))
        .await
        .unwrap();
    let DatasetPushResult::Applied(record) = &inserted[0] else {
        panic!("seed must be new")
    };
    change.operation_id = uuid::Uuid::new_v4().to_string();
    change.base_revision = record.revision;
    change.row.row = None;
    let removed = store.push(&workspace, &[change]).await.unwrap();
    assert!(matches!(&removed[0], DatasetPushResult::Applied(_)));
    settle(&desktop).await;
    assert_eq!(count(&open(dir.path()), TEST_FEED), 0);

    let pulse = |gap| {
        store.heartbeat(
            &workspace,
            Heartbeat {
                continuing: false,
                owner: OWNER,
                device: "nas",
                ready: true,
                profiles: false,
                pending: 0,
                last_upload: None,
                gap,
            },
        )
    };
    pulse(None).await.unwrap();
    let status = desktop.collector_status(OWNER, false).await.unwrap();
    desktop
        .switch_collector(request(status, true), || true)
        .await
        .unwrap();
    let before = store.head(&workspace).await.unwrap();
    pulse(Some("2026-12-01T01:02:00Z / open")).await.unwrap();
    let status = desktop.collector_status(OWNER, false).await.unwrap();
    assert!(status.managed && status.online && !status.ready && status.local_standby);
    observe(&db, "2026-12-01T01:02:01Z", "wrld_test:1", "wrld_test:2");
    for (time, from, to) in [
        ("2026-12-01T01:03:00Z", "wrld_test:1", "wrld_test:2"),
        ("2026-12-01T01:03:02Z", "wrld_test:2", "wrld_test:1"),
        ("2026-12-01T01:03:04Z", "wrld_test:1", "wrld_test:2"),
    ] {
        observe(&db, time, from, to);
    }
    let base = chrono::DateTime::parse_from_rfc3339("2026-12-01T02:00:00Z").unwrap();
    for i in 0..1025 {
        let time = (base + chrono::Duration::seconds(i * 30)).to_rfc3339();
        observe(&db, &time, "wrld_test:2", "wrld_test:3");
    }
    settle(&desktop).await;
    assert_eq!(store.head(&workspace).await.unwrap(), before);
    assert_eq!(
        desktop
            .collector_status(OWNER, false)
            .await
            .unwrap()
            .local_pending,
        1029
    );

    pulse(Some("2026-12-01T01:02:00Z / 2026-12-01T11:00:00Z"))
        .await
        .unwrap();
    assert_eq!(visible(&db), 1029);
    let first = desktop.sync_now().await.unwrap();
    assert!(first.last_error.is_none(), "{:?}", first.last_error);
    let status = desktop.collector_status(OWNER, false).await.unwrap();
    assert_eq!((status.local_pending, status.local_recovered), (5, 1023));
    assert_eq!(visible(&db), 1028);
    drop(desktop);
    drop(db);
    let (db, desktop) = new_profile(dir.path());
    assert_eq!(visible(&db), 1028);
    settle(&desktop).await;
    let status = desktop.collector_status(OWNER, false).await.unwrap();
    assert_eq!(
        (
            status.local_buffered,
            status.local_pending,
            status.local_recovered
        ),
        (0, 0, 1028)
    );
    assert_eq!(store.head(&workspace).await.unwrap(), before + 1028);
    let sql = open(dir.path());
    assert_eq!(count(&sql, TEST_FEED), 1028);
    assert_eq!(visible(&db), 1028);
    let states: Vec<String> = sql
        .prepare("SELECT location FROM usrSyncfixture_feed_gps ORDER BY created_at LIMIT 3")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(states, ["wrld_test:2", "wrld_test:1", "wrld_test:2"]);
}

#[tokio::test]
#[ignore = "requires a fresh isolated PostgreSQL test database on localhost"]
async fn roster_recovery_keeps_collector_time_and_preserves_real_transitions() {
    let (url, store) = fresh_store();
    let (dir, n) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (db, desktop) = new_profile(dir.path());
    let (nas_db, _) = new_profile(n.path());
    for source in [&db, &nas_db] {
        vrcx_0_persistence::realtime::ensure_realtime_tables(source, "usrSyncfixture").unwrap();
    }
    enroll(&desktop, &url).await;
    let workspace = store.probe().await.unwrap().unwrap();
    let mut nas = CollectorSync::new(nas_db.clone(), n.path(), OWNER, &url, false).unwrap();
    nas.tick(true, None).await.unwrap();
    let status = desktop.collector_status(OWNER, false).await.unwrap();
    desktop
        .switch_collector(request(status, true), || true)
        .await
        .unwrap();
    assert!(nas.tick(true, None).await.unwrap().active);
    settle(&desktop).await;
    let add = |db: &DatabaseService, id: &str, time: &str, roster: bool| {
        write_realtime_batch(
            db,
            &OwnerId::new(OWNER),
            &RealtimePersistenceBatch {
                roster_reconciliation: roster,
                friend_log_upserts: vec![vrcx_0_contracts::realtime::FriendLogUpsert {
                    target_user_id: id.into(),
                    display_name: "New".into(),
                    trust_level: "Known".into(),
                    created_at: time.into(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        )
        .unwrap();
    };
    let remove = |db: &DatabaseService, id: &str| {
        write_realtime_batch(
            db,
            &OwnerId::new(OWNER),
            &RealtimePersistenceBatch {
                friend_log_deletes: vec![vrcx_0_contracts::realtime::FriendLogDelete {
                    target_user_id: id.into(),
                    created_at: "2026-12-22T01:00:00Z".into(),
                }],
                ..Default::default()
            },
        )
        .unwrap();
    };
    let original = "2026-12-21T17:11:00Z";
    let later = "2026-12-22T02:10:25Z";
    for user in ["usr_duplicate", "usr_live", "usr_return", "usr_batch"] {
        add(&nas_db, user, original, false);
    }
    remove(&nas_db, "usr_return");
    nas.tick(true, None).await.unwrap();
    let head = store.head(&workspace).await.unwrap();
    // The desktop has not pulled the NAS history before reconciling its roster.
    add(&db, "usr_batch", original, false);
    remove(&db, "usr_batch");
    for user in [
        "usr_duplicate",
        "usr_live",
        "usr_return",
        "usr_batch",
        "usr_new",
    ] {
        add(&db, user, later, user != "usr_live");
    }
    nas.tick(
        true,
        Some("2026-12-22T02:00:49Z / 2026-12-22T02:01:09Z".into()),
    )
    .await
    .unwrap();
    settle(&desktop).await;
    let rows = store.pull(&workspace, head, 128).await.unwrap();
    let mut added: Vec<_> = rows
        .iter()
        .filter(|r| r.row.key.table.ends_with("_friend_log_history"))
        .map(|r| serde_json::from_str::<serde_json::Value>(r.row.row.as_ref().unwrap()).unwrap())
        .filter(|v| v["type"] == "Friend" && v["created_at"] == later)
        .map(|v| v["user_id"].as_str().unwrap().to_string())
        .collect();
    added.sort();
    assert_eq!(added, ["usr_batch", "usr_live", "usr_new", "usr_return"]);
    let local = open(dir.path());
    let sql =
        "SELECT created_at FROM usrSyncfixture_friend_log_history WHERE user_id='usr_duplicate'";
    let times: Vec<String> = local
        .prepare(sql)
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(times, [original]);
    assert_eq!(
        desktop
            .collector_status(OWNER, false)
            .await
            .unwrap()
            .local_pending,
        0
    );
}

#[tokio::test]
#[ignore = "requires a fresh isolated PostgreSQL test database on localhost"]
async fn restart_reconciles_delayed_history_across_pages() {
    let (url, store) = fresh_store();
    let (dir, n) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (db, desktop) = new_profile(dir.path());
    let (nas_db, _) = new_profile(n.path());
    for source in [&db, &nas_db] {
        vrcx_0_persistence::realtime::ensure_realtime_tables(source, "usrSyncfixture").unwrap();
    }
    enroll(&desktop, &url).await;
    let workspace = store.probe().await.unwrap().unwrap();
    let mut nas = CollectorSync::new(nas_db.clone(), n.path(), OWNER, &url, false).unwrap();
    nas.tick(true, None).await.unwrap();
    let status = desktop.collector_status(OWNER, false).await.unwrap();
    desktop
        .switch_collector(request(status, true), || true)
        .await
        .unwrap();
    assert!(nas.tick(true, None).await.unwrap().active);
    settle(&desktop).await;
    let log = |db: &DatabaseService, id: &str, time: &str, kind: &str, from: &str, to: &str| {
        vrcx_0_persistence::friends::friend_log_history_add(
            db,
            OWNER.into(),
            vec![serde_json::from_value(serde_json::json!({
                "createdAt":time, "userId":id, "type":kind,
                "previousDisplayName":from,"displayName":to,
                "previousTrustLevel":from,"trustLevel":to,"friendNumber":76
            }))
            .unwrap()],
        )
        .unwrap();
    };
    let early = "2026-12-24T03:43:51Z";
    let restart = "2026-12-24T05:55:11Z";
    let gap = "2026-12-24T02:11:36Z / 2026-12-24T05:55:20Z";
    for (id, kind) in [
        ("usr_name", "DisplayName"),
        ("usr_rank", "TrustLevel"),
        ("usr_add", "Friend"),
        ("usr_remove", "Unfriend"),
        ("usr_cycle", "DisplayName"),
    ] {
        log(&db, id, early, kind, "A", "B");
        log(&nas_db, id, restart, kind, "A", "B");
    }
    observe(&db, early, "wrld_test:1", "wrld_test:2");
    observe(&nas_db, restart, "wrld_test:1", "wrld_test:2");
    log(
        &db,
        "usr_outside",
        "2026-12-24T01:00:00Z",
        "DisplayName",
        "A",
        "B",
    );
    log(&nas_db, "usr_outside", restart, "DisplayName", "A", "B");
    for (source, time) in [(&db, early), (&nas_db, restart)] {
        let feed_entries = [
            serde_json::json!({"type":"Online","location":"private","worldName":"","groupName":""}),
            serde_json::json!({"type":"Offline","location":"private","worldName":"","groupName":""}),
            serde_json::json!({"type":"Bio","bio":"new","previousBio":"old"}),
            serde_json::json!({"type":"Status","status":"busy","previousStatus":"active",
                "statusDescription":"new","previousStatusDescription":"old"}),
            serde_json::json!({"type":"Avatar","ownerId":"usr_owner","previousOwnerId":"usr_other",
                "avatarName":"new","previousAvatarName":"old","currentAvatarImageUrl":"new.png",
                "previousCurrentAvatarImageUrl":"old.png"}),
        ].into_iter().map(|mut data|{
            data["created_at"]=serde_json::json!(time);
            data["userId"]=serde_json::json!(format!("usr_{}",data["type"].as_str().unwrap()));
            data["displayName"]=serde_json::json!("Friend");
            serde_json::from_value(data).unwrap()
        }).collect();
        write_realtime_batch(
            source,
            &OwnerId::new(OWNER),
            &RealtimePersistenceBatch {
                feed_entries,
                ..Default::default()
            },
        )
        .unwrap();
    }
    log(&db, "usr_changed", early, "DisplayName", "A", "B");
    log(&nas_db, "usr_changed", restart, "DisplayName", "A", "C");
    for i in 0..128 {
        log(&db, &format!("usr_only{i}"), early, "DisplayName", "A", "B");
    }
    log(
        &db,
        "usr_cycle",
        "2026-12-24T04:10:00Z",
        "DisplayName",
        "B",
        "A",
    );
    log(
        &db,
        "usr_cycle",
        "2026-12-24T04:35:00Z",
        "DisplayName",
        "A",
        "B",
    );
    nas.tick(true, Some(gap.into())).await.unwrap();
    settle(&desktop).await;
    let local = open(dir.path());
    let history = "usrSyncfixture_friend_log_history";
    for (id, n) in [
        ("usr_name", 1),
        ("usr_rank", 1),
        ("usr_add", 1),
        ("usr_remove", 1),
        ("usr_outside", 2),
        ("usr_changed", 2),
        ("usr_cycle", 3),
    ] {
        assert_eq!(
            local
                .query_row(
                    &format!("SELECT COUNT(*) FROM {history} WHERE user_id=?1"),
                    [id],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
            n,
            "{id}"
        );
    }
    assert_eq!(count(&local, TEST_FEED), 1);
    for (kind, total) in [
        ("online_offline", 2),
        ("bio", 1),
        ("avatar", 1),
        ("status", 1),
    ] {
        assert_eq!(
            count(&local, &format!("usrSyncfixture_feed_{kind}")),
            total,
            "{kind}"
        );
    }
    assert_eq!(count(&local, history), 139);
    let cycle = local
        .prepare(&format!(
            "SELECT created_at FROM {history} WHERE user_id='usr_cycle' ORDER BY created_at"
        ))
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap();
    assert_eq!(cycle, [early, "2026-12-24T04:10:00Z", restart]);
    assert_eq!(
        desktop
            .collector_status(OWNER, false)
            .await
            .unwrap()
            .local_pending,
        0
    );
    let head = store.head(&workspace).await.unwrap();
    settle(&desktop).await;
    assert_eq!(store.head(&workspace).await.unwrap(), head);
}

#[tokio::test]
#[ignore = "requires a fresh isolated PostgreSQL test database on localhost"]
async fn manual_dedup_rechecks_gap_and_only_retires_selected_sources() {
    let (url, store) = fresh_store();
    let dir = tempfile::tempdir().unwrap();
    let (db, desktop) = new_profile(dir.path());
    vrcx_0_persistence::realtime::ensure_realtime_tables(&db, "usrSyncfixture").unwrap();
    enroll(&desktop, &url).await;
    let workspace = store.probe().await.unwrap().unwrap();
    let seed_dir = tempfile::tempdir().unwrap();
    let (seed, _) = new_profile(seed_dir.path());
    vrcx_0_persistence::realtime::ensure_realtime_tables(&seed, "usrSyncfixture").unwrap();
    for (time, a, b) in [
        ("2026-12-22T01:00:00Z", "A", "B"),
        ("2026-12-22T05:00:00Z", "A", "B"),
        ("2026-12-23T01:00:00Z", "C", "D"),
        ("2026-12-23T02:00:00Z", "D", "C"),
        ("2026-12-23T03:00:00Z", "C", "D"),
        ("2026-12-24T03:43:51Z", "E", "F"),
        ("2026-12-24T05:55:11Z", "E", "F"),
    ] {
        observe(&seed, time, a, b);
    }
    let history = "usrSyncfixture_friend_log_history";
    for time in ["2026-12-24T03:43:51Z", "2026-12-24T05:55:11Z"] {
        vrcx_0_persistence::friends::friend_log_history_add(
            &seed,
            OWNER.into(),
            vec![serde_json::from_value(serde_json::json!({
                "createdAt":time,"type":"DisplayName","userId":"usr_rename",
                "displayName":"After","previousDisplayName":"Before","friendNumber":76
            }))
            .unwrap()],
        )
        .unwrap();
    }
    let changes = dataset::scan(&seed)
        .unwrap()
        .rows
        .into_iter()
        .filter(|r| r.key.table == TEST_FEED || r.key.table == history)
        .map(|row| {
            let source = if row.row.as_ref().unwrap().contains("T05:") {
                "nas"
            } else {
                "desktop"
            };
            DatasetMutation {
                operation_id: uuid::Uuid::new_v4().to_string(),
                source_id: Some(source.into()),
                base_revision: 0,
                row,
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(changes.len(), 9);
    store.push(&workspace, &changes).await.unwrap();
    settle(&desktop).await;
    let pulse = |gap| {
        store.heartbeat(
            &workspace,
            Heartbeat {
                owner: OWNER,
                device: "nas",
                ready: true,
                profiles: false,
                pending: 0,
                continuing: false,
                last_upload: None,
                gap,
            },
        )
    };
    let gap = Some("2026-12-24T02:11:36Z / 2026-12-24T05:55:20Z");
    pulse(gap).await.unwrap();
    let sql = open(dir.path());
    let head = store.head(&workspace).await.unwrap();
    for bad in [vec![], vec![3], vec![0, 0]] {
        let scan = desktop.preview_dedup().await.unwrap();
        assert!(desktop.confirm_dedup(scan.token, bad).await.is_err());
    }
    let scan = desktop.preview_dedup().await.unwrap();
    pulse(None).await.unwrap();
    assert!(desktop.confirm_dedup(scan.token, vec![0]).await.is_err());
    assert_eq!(store.head(&workspace).await.unwrap(), head);
    assert_eq!(count(&sql, TEST_FEED), 7);
    assert!(!dir.path().join("dedup-backups").exists());
    pulse(gap).await.unwrap();
    let scan = desktop.preview_dedup().await.unwrap();
    assert_eq!(scan.items.len(), 3);
    assert_eq!(scan.items[0].category, "recovery");
    assert_eq!(scan.items[0].keep.time, "2026-12-24T05:55:11Z");
    assert_eq!(scan.items[1].category, "recovery");
    assert_eq!(scan.items[2].category, "review");
    let rename = scan
        .items
        .iter()
        .position(|item| item.event == "DisplayName")
        .unwrap();
    assert_eq!(scan.items[rename].keep.time, "2026-12-24T05:55:11Z");
    assert!(scan.items[rename].remove.detail.contains("Before → After"));
    let result = desktop
        .confirm_dedup(scan.token, vec![rename as u32])
        .await
        .unwrap();
    assert_eq!((result.total, result.remote, result.local), (1, 1, 1));
    settle(&desktop).await;
    assert_eq!(count(&sql, history), 1);
    assert_eq!(
        sql.query_row(&format!("SELECT created_at FROM {history}"), [], |r| r
            .get::<_, String>(
            0
        ))
        .unwrap(),
        "2026-12-24T05:55:11Z"
    );
    assert_eq!(count(&sql, TEST_FEED), 7);
    let remaining = desktop.preview_dedup().await.unwrap();
    assert_eq!(remaining.items.len(), 2);
    assert_eq!(remaining.items[0].category, "recovery");
    assert_eq!(remaining.items[1].category, "review");
    assert_eq!(
        desktop
            .confirm_dedup(remaining.token, vec![0, 1])
            .await
            .unwrap()
            .total,
        2
    );
    assert_eq!(count(&sql, TEST_FEED), 5);
}
