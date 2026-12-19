use super::*;
use crate::dataset::{self, standby};
use vrcx_0_sync_protocol::dataset::collection::StandbyScope;

fn bind(db: &DatabaseService) -> crate::Result<StandbyScope> {
    let scope = StandbyScope {
        owner: "usr_self".into(),
        workspace: "one".into(),
        profile_id: dataset::ensure_profile_id(db)?,
        device: "nas".into(),
        generation: 1,
    };
    standby::activate(db, &scope, 1000, None)?;
    Ok(scope)
}

#[test]
fn desktop_sleep_and_failed_polls_do_not_publish_roster_replays() -> crate::Result<()> {
    let dir = TestDir::new("standby-continuity");
    let db = DatabaseService::new(&dir.path.join("data.sqlite3"))?;
    let scope = bind(&db)?;
    let observe = |name: &str| {
        write_realtime_batch(
            &db,
            &OwnerId::new(&scope.owner),
            &RealtimePersistenceBatch {
                friend_log_upserts: vec![FriendLogUpsert {
                    target_user_id: "usr_friend".into(),
                    display_name: name.into(),
                    trust_level: "Known".into(),
                    friend_number: 1,
                    created_at: "2026-12-18T11:59:42Z".into(),
                    force_history: false,
                }],
                ..Default::default()
            },
        )
    };
    observe("Old")?;
    assert!(standby::checkpoint(
        &db,
        &scope,
        42000,
        None,
        false,
        Some(900)
    )?);
    assert!(standby::batch(&db, &scope)?.is_empty());
    standby::interrupt(&db, &scope.workspace, &scope.profile_id, None)?;
    observe("New")?;
    assert_eq!(standby::report(&db, &scope)?.pending, 2);
    assert!(!standby::checkpoint(
        &db,
        &scope,
        43000,
        None,
        false,
        Some(900)
    )?);
    assert!(standby::checkpoint(
        &db,
        &scope,
        43001,
        None,
        false,
        Some(900)
    )?);
    assert!(standby::batch(&db, &scope)?.is_empty());
    // An actual restart breaks continuity. A lost acknowledgement survives
    // subsequent healthy checkpoints.
    assert!(standby::checkpoint(
        &db,
        &scope,
        44000,
        None,
        false,
        Some(43900)
    )?);
    let pending = standby::batch(&db, &scope)?;
    assert_eq!(pending.len(), 2);
    standby::checkpoint(&db, &scope, 46000, None, false, Some(43900))?;
    assert_eq!(standby::batch(&db, &scope)?, pending);
    Ok(())
}

#[test]
fn same_feed_payloads_as_normal_desktop_without_duplicate_history() -> crate::Result<()> {
    let dir = TestDir::new("standby-payloads");
    let primary = DatabaseService::new(&dir.path.join("primary.sqlite3"))?;
    let desktop = DatabaseService::new(&dir.path.join("desktop.sqlite3"))?;
    let scope = bind(&desktop)?;
    let owner = OwnerId::new(&scope.owner);
    let stamp = "2026-12-12T09:10:00Z";
    let feed = |fields: serde_json::Value| {
        let mut row = json!({"created_at":stamp, "userId":"usr_friend","displayName":"测试 🎵"});
        row.as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        serde_json::from_value::<FeedLiveEntry>(row).unwrap()
    };
    let batch = RealtimePersistenceBatch {
        feed_entries: vec![
            online_entry(stamp, "wrld_test:42", "Test"),
            feed(
                json!({"type":"Offline","location":"offline","time":123,"worldName":"","groupName":""}),
            ),
            feed(
                json!({"type":"GPS","location":"wrld_test:123","previousLocation":"private","time":0,"worldName":"A","groupName":""}),
            ),
            feed(json!({"type":"Bio","bio":"new","previousBio":"old"})),
            feed(
                json!({"type":"Status","status":"active","previousStatus":"active","statusDescription":"新签名","previousStatusDescription":"之前"}),
            ),
            feed(
                json!({"type":"Avatar","ownerId":"usr_creator","previousOwnerId":"","avatarName":"A","previousAvatarName":"","currentAvatarImageUrl":"now","previousCurrentAvatarImageUrl":"before"}),
            ),
        ],
        ..Default::default()
    };
    write_realtime_batch(&primary, &owner, &batch)?;
    write_realtime_batch(&desktop, &owner, &batch)?;
    let expected = dataset::scan(&primary)?
        .rows
        .into_iter()
        .filter(|r| r.key.table.contains("_feed_"))
        .collect::<Vec<_>>();
    assert_eq!(expected.len(), 6);
    assert_eq!(standby::report(&desktop, &scope)?.buffered, 6);
    let visible = |db| -> crate::Result<_> {
        let input = serde_json::from_value(json!({"userId":"usr_self","maxRows":10}))?;
        let mut rows = crate::feed::feed_latest_query(db, input, vec![], 0, true)?.rows;
        for row in &mut rows {
            row.row_id = None;
            row.source_rank = None;
        }
        Ok(serde_json::to_value(rows)?)
    };
    assert_eq!(visible(&desktop)?, visible(&primary)?);
    standby::interrupt(&desktop, &scope.workspace, &scope.profile_id, None)?;
    assert!(!standby::checkpoint(
        &desktop, &scope, 1001, None, false, None
    )?);
    assert!(!standby::checkpoint(
        &desktop, &scope, 1001, None, false, None
    )?);
    assert!(standby::checkpoint(
        &desktop, &scope, 1002, None, false, None
    )?);
    let changes = standby::batch(&desktop, &scope)?;
    assert_eq!(changes.len(), 6);
    for m in changes {
        assert!(expected.contains(&m.row), "{:?}", m.row.key);
        assert!(vrcx_0_sync_protocol::dataset::event::observation(&m.row).is_some());
    }
    Ok(())
}

#[test]
fn local_write_failure_rolls_back_the_roster_and_buffer_together() -> crate::Result<()> {
    let dir = TestDir::new("standby-full");
    let db = DatabaseService::new(&dir.path.join("data.sqlite3"))?;
    let scope = bind(&db)?;
    let owner = OwnerId::new(&scope.owner);
    let batch = RealtimePersistenceBatch {
        friend_log_upserts: vec![FriendLogUpsert {
            target_user_id: "usr_friend".into(),
            display_name: "Friend".into(),
            trust_level: "Known".into(),
            friend_number: 1,
            created_at: "2026-12-12T09:10:00Z".into(),
            force_history: false,
        }],
        ..Default::default()
    };
    let conn = rusqlite::Connection::open(db.db_path()).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_standby BEFORE INSERT ON dataset_sync_standby_queue
        BEGIN SELECT RAISE(ABORT,'no space'); END;",
    )
    .unwrap();
    assert!(write_realtime_batch(&db, &owner, &batch).is_err());
    assert_eq!(standby::report(&db, &scope)?.buffered, 0);
    assert!(crate::friends::friend_log_current_list(&db, scope.owner.clone())?.is_empty());
    conn.execute_batch("DROP TRIGGER fail_standby;").unwrap();
    write_realtime_batch(&db, &owner, &batch)?;
    assert_eq!(standby::report(&db, &scope)?.buffered, 1);
    assert_eq!(
        crate::friends::friend_log_current_list(&db, scope.owner.clone())?.len(),
        1
    );
    Ok(())
}

#[test]
fn only_healthy_overlap_expires_and_new_assignments_cannot_claim_old_rows() -> crate::Result<()> {
    let dir = TestDir::new("standby-aging");
    let db = DatabaseService::new(&dir.path.join("data.sqlite3"))?;
    let scope = bind(&db)?;
    let owner = OwnerId::new(&scope.owner);
    let batch = RealtimePersistenceBatch {
        feed_entries: vec![online_entry("2026-12-12T09:10:00Z", "wrld_a:1", "A")],
        ..Default::default()
    };
    write_realtime_batch(&db, &owner, &batch)?;
    let age = || {
        db.execute_non_query(
            "UPDATE dataset_sync_standby_queue SET captured=1",
            &Default::default(),
        )
    };
    age()?;
    standby::checkpoint(&db, &scope, 1002, None, false, None)?;
    assert_eq!(standby::report(&db, &scope)?.buffered, 0);
    standby::interrupt(&db, &scope.workspace, &scope.profile_id, None)?;
    write_realtime_batch(&db, &owner, &batch)?;
    age()?;
    standby::checkpoint(&db, &scope, 1003, None, false, None)?;
    standby::checkpoint(&db, &scope, 1004, None, false, None)?;
    standby::checkpoint(&db, &scope, 1005, None, false, None)?;
    assert_eq!(standby::batch(&db, &scope)?.len(), 1);
    let next = StandbyScope {
        generation: 3,
        ..scope.clone()
    };
    standby::activate(&db, &next, 1006, None)?;
    assert_eq!(standby::report(&db, &next)?.isolated, 1);
    assert!(standby::batch(&db, &next)?.is_empty());
    assert!(standby::checkpoint(&db, &next, 999, None, false, None).is_err());
    crate::collection_mode::set_managed(&db, &scope.owner, false)?;
    write_realtime_batch(&db, &owner, &batch)?;
    assert_eq!(standby::report(&db, &next)?.buffered, 0);
    assert_eq!(standby::batch(&db, &scope)?.len(), 1);
    Ok(())
}

#[test]
fn restored_profile_never_appends_to_the_original_queue() -> crate::Result<()> {
    let dir = TestDir::new("standby-restore");
    let db = DatabaseService::new(&dir.path.join("data.sqlite3"))?;
    let scope = bind(&db)?;
    let owner = OwnerId::new(&scope.owner);
    let receive = |stamp| {
        write_realtime_batch(
            &db,
            &owner,
            &RealtimePersistenceBatch {
                feed_entries: vec![online_entry(stamp, "wrld_a:1", "A")],
                ..Default::default()
            },
        )
    };
    receive("2026-12-12T09:10:00Z")?;
    let new_scope = StandbyScope {
        profile_id: dataset::renew_profile_id(&db)?,
        ..scope.clone()
    };
    assert!(!standby::report(&db, &scope)?.active);
    assert!(standby::activate(&db, &scope, 1010, None).is_err());
    receive("2026-12-12T09:11:00Z")?;
    assert_eq!(standby::report(&db, &scope)?.buffered, 1);
    standby::activate(&db, &new_scope, 1010, None)?;
    assert_eq!(standby::report(&db, &new_scope)?.buffered, 0);
    receive("2026-12-12T09:12:00Z")?;
    assert_eq!(standby::report(&db, &new_scope)?.buffered, 1);
    assert_eq!(standby::report(&db, &scope)?.buffered, 1);
    Ok(())
}

#[test]
fn standby_survives_restart_and_is_private_until_verified() -> crate::Result<()> {
    let dir = TestDir::new("standby-restart");
    let path = dir.path.join("VRCX-0.sqlite3");
    let db = DatabaseService::new(&path)?;
    let owner = OwnerId::new("usr_self");
    let scope = StandbyScope {
        owner: owner.to_string(),
        workspace: "one".into(),
        profile_id: dataset::ensure_profile_id(&db)?,
        device: "nas".into(),
        generation: 1,
    };
    let now = chrono::Utc::now().timestamp();
    standby::activate(&db, &scope, now, None)?;
    let stamp = "2026-12-12T09:10:00Z";
    let event = RealtimePersistenceBatch {
        friend_log_upserts: vec![FriendLogUpsert {
            target_user_id: "usr_friend".into(),
            display_name: "Friend".into(),
            trust_level: "Known".into(),
            friend_number: 1,
            created_at: stamp.into(),
            force_history: false,
        }],
        feed_entries: vec![online_entry(stamp, "wrld_a:1", "A")],
        ..Default::default()
    };
    write_realtime_batch(&db, &owner, &event)?;
    assert_eq!(standby::report(&db, &scope)?.buffered, 2);
    assert!(standby::batch(&db, &scope)?.is_empty());
    assert!(dataset::scan(&db)?
        .rows
        .iter()
        .all(|r| !r.key.table.contains("standby")
            && !r.key.table.contains("_feed_")
            && !r.key.table.ends_with("_friend_log_history")));
    let backup = dir.path.join("cloud.sqlite3");
    db.vacuum_into(&backup)?;
    dataset::sanitize_backup_snapshot(&backup, dataset::DatasetUploads::ALL)?;
    let copy = rusqlite::Connection::open(backup).unwrap();
    assert_eq!(
        copy.query_row(
            "SELECT count(*) FROM sqlite_schema WHERE name LIKE 'dataset_sync_standby%'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    drop(copy);
    drop(db);
    let db = DatabaseService::new(&path)?;
    standby::activate(&db, &scope, now + 210, None)?;
    standby::checkpoint(&db, &scope, now + 210, None, false, None)?;
    let first = standby::batch(&db, &scope)?;
    assert_eq!(first.len(), 2);
    assert!(
        first
            .iter()
            .all(|m| m.base_revision == 0
                && m.source_id.as_deref() == Some(scope.profile_id.as_str()))
    );
    assert_eq!(standby::batch(&db, &scope)?, first);
    let mut other = scope.clone();
    other.workspace = "two".into();
    assert!(standby::batch(&db, &other)?.is_empty());
    let receipts = [
        (first[0].operation_id.clone(), true),
        (first[1].operation_id.clone(), false),
    ];
    standby::acknowledge(&db, &scope, &receipts)?;
    standby::acknowledge(&db, &scope, &receipts)?;
    assert_eq!(standby::report(&db, &scope)?.recovered, 1);
    assert_eq!(standby::report(&db, &scope)?.buffered, 0);
    Ok(())
}
