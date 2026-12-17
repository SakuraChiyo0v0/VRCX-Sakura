use super::*;
use vrcx_0_collector_sync::CollectorSync;
use vrcx_0_sync_postgres::{
    dataset::collection::{connection_pool, connection_url},
    DatasetStore,
};
use vrcx_0_sync_protocol::dataset::DatasetMutation;

mod standby;

const OWNER: &str = "usr_Sync-fixture";

fn request(status: CollectorStatus, enabled: bool) -> CollectorSwitch {
    CollectorSwitch {
        owner: status.owner,
        workspace: status.workspace,
        device: status.device.unwrap(),
        generation: status.generation,
        enabled,
    }
}

#[tokio::test]
#[ignore = "requires a fresh isolated PostgreSQL test database on localhost"]
async fn two_desktops_only_read_nas_history_until_normal_release() {
    let url = std::env::var("VRCX_DATASET_DATABASE_URL").unwrap();
    let address = url::Url::parse(&url).unwrap();
    assert_eq!(address.host_str(), Some("127.0.0.1"));
    assert!(address.path().starts_with("/vrcx_dataset_desktop_test"));
    secrets::init_secrets(Some([82; 32]), false);
    let (left_dir, right_dir, nas_dir) = (
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    let (left_db, left) = new_profile(left_dir.path());
    let (right_db, right) = new_profile(right_dir.path());
    let (nas_db, _) = new_profile(nas_dir.path());
    for db in [&left_db, &right_db] {
        vrcx_0_persistence::realtime::ensure_realtime_tables(db, "usrSyncfixture").unwrap();
    }
    let left_sql = open(left_dir.path());
    let right_sql = open(right_dir.path());
    let nas_sql = open(nas_dir.path());
    enroll(&left, &url).await;
    enroll(&right, &url).await;
    settle(&left).await;
    settle(&right).await;
    let store = DatasetStore::new(connection_pool(connection_url(&url).unwrap()));
    let workspace = store.probe().await.unwrap().unwrap();
    let head = store.head(&workspace).await.unwrap();
    let start = || CollectorSync::new(nas_db.clone(), nas_dir.path(), OWNER, &url, false).unwrap();
    let mut nas = start();
    assert!(!nas.tick(true, None).await.unwrap().active);
    let status = left.collector_status(OWNER, true).await.unwrap();
    assert!(status.blocker.is_some());
    assert_eq!(store.head(&workspace).await.unwrap(), head);
    let status = left.collector_status(OWNER, false).await.unwrap();
    assert!(status.ready && !status.managed);
    let valid = std::sync::atomic::AtomicBool::new(true);
    assert!(left
        .switch_collector(request(status.clone(), true), || valid
            .swap(false, Ordering::AcqRel))
        .await
        .is_err());
    assert!(!left.db.is_managed(OWNER).unwrap());
    let (journal, _, _) = left.active().unwrap();
    journal
        .0
        .execute("INSERT INTO conflicts VALUES ('memos','draft',1,'{}')", [])
        .unwrap();
    assert!(left
        .switch_collector(request(status.clone(), true), || true)
        .await
        .is_err());
    assert!(!left.db.is_managed(OWNER).unwrap());
    assert!(!store.collection_controls(&workspace).await.unwrap()[0].managed);
    journal
        .0
        .execute("DELETE FROM conflicts WHERE identity='draft'", [])
        .unwrap();
    let stale = request(status.clone(), true);
    left.switch_collector(request(status, true), || true)
        .await
        .unwrap();
    assert!(left.switch_collector(stale, || true).await.is_err());
    assert!(nas.tick(true, None).await.unwrap().active);
    settle(&right).await;
    for desktop in [&left, &right] {
        assert!(desktop.db.is_managed(OWNER).unwrap());
        assert!(!desktop.db.is_managed("usr_other").unwrap());
    }
    assert!(right.take_collection_changed());
    assert!(!right.take_collection_changed());
    right.pause(true).await.unwrap();
    assert!(right.collector_status(OWNER, false).await.unwrap().managed);
    assert!(right.db.is_managed(OWNER).unwrap());
    right.pause(false).await.unwrap();
    let (_, binding, _) = left.active().unwrap();
    assert!(left
        .check_collection_workspace(&journal, &binding.profile_id, Some("elsewhere"))
        .is_err());
    // Neither desktop synchronizes while the two test events occur.
    nas_sql
        .execute(
            "INSERT INTO usrSyncfixture_feed_online_offline
        (created_at,user_id,display_name,type,location,time)
        VALUES('2026-12-01T01:00:00Z','usr_friend','Friend','Online','wrld_test:1',0)",
            [],
        )
        .unwrap();
    friend_location(&nas_sql, "2026-12-01T01:02:00Z");
    assert_eq!(nas.report().pending, 2);
    drop(nas);
    let mut nas = start();
    assert!(nas.active());
    assert_eq!(nas.tick(true, None).await.unwrap().pending, 0);
    let rows = store.pull(&workspace, head, 128).await.unwrap();
    let history: Vec<_> = rows
        .iter()
        .filter(|r| r.row.key.table.contains("_feed_"))
        .collect();
    assert_eq!(history.len(), 2);
    let stale_batch = DatasetMutation {
        operation_id: uuid::Uuid::new_v4().to_string(),
        source_id: None,
        base_revision: 0,
        row: history[1].row.clone(),
    };
    assert!(store
        .push(&workspace, std::slice::from_ref(&stale_batch))
        .await
        .is_err());
    let (mut old, _, _) = right.active().unwrap();
    old.enqueue(&[stale_batch]).unwrap();
    for (desktop, sql) in [(&left, &left_sql), (&right, &right_sql)] {
        settle(desktop).await;
        settle(desktop).await;
        assert_eq!(count(sql, TEST_FEED), 1);
        assert_eq!(count(sql, "usrSyncfixture_feed_online_offline"), 1);
    }
    assert_eq!(old.held_keys().unwrap().len(), 1);
    // A non-managed change still uploads. Neither a local purge nor delayed
    // desktop observations may alter the authoritative feed.
    left_sql
        .execute("DELETE FROM usrSyncfixture_feed_gps", [])
        .unwrap();
    location(&left_sql, "2026-12-01T01:03:00Z", "wrld_local");
    friend_location(&right_sql, "2026-12-01T01:04:30Z");
    friend_location(&nas_sql, "2026-12-01T01:04:00Z");
    settle(&left).await;
    settle(&right).await;
    nas.tick(true, None).await.unwrap();
    settle(&left).await;
    settle(&right).await;
    assert_eq!(count(&right_sql, "gamelog_location"), 1);
    let rows = store.pull(&workspace, head, 128).await.unwrap();
    let gps: Vec<_> = rows
        .iter()
        .filter(|r| r.row.key.table == TEST_FEED)
        .collect();
    assert_eq!(gps.len(), 2);
    assert!(gps.iter().all(|r| r.row.row.is_some()));
    let status = left.collector_status(OWNER, false).await.unwrap();
    left.switch_collector(request(status, false), || true)
        .await
        .unwrap();
    assert!(left.collector_status(OWNER, false).await.unwrap().releasing);
    assert!(left.db.is_managed(OWNER).unwrap());
    friend_location(&nas_sql, "2026-12-01T01:06:00Z");
    let result = nas.tick(true, None).await.unwrap();
    assert!(!result.active && result.pending == 0);
    settle(&left).await;
    settle(&right).await;
    assert!(!left.db.is_managed(OWNER).unwrap() && !right.db.is_managed(OWNER).unwrap());
    assert!(right.take_collection_changed());
    friend_location(&left_sql, "2026-12-01T01:10:00Z");
    settle(&left).await;
    settle(&right).await;
    let rows = store.pull(&workspace, head, 128).await.unwrap();
    assert_eq!(
        rows.iter().filter(|r| r.row.key.table == TEST_FEED).count(),
        4
    );
}
