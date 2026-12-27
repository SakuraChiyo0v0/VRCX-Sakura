use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rusqlite::Connection;
use vrcx_0_application::profile::ProfileBackupRuntime;
use vrcx_0_application_core::{RuntimeBackgroundJobs, RuntimeEventBus, TaskSupervisor};
use vrcx_0_outbound_adapters::{LocalProfileBackupDeps, LocalProfileBackupPort};
use vrcx_0_persistence::profile_backup::{consume_pending_profile_restore, DATABASE_FILE_NAME};
use vrcx_0_persistence::{dataset, secrets, storage::StorageService, DatabaseService};

use super::*;
use super::{DatabaseEngine, DatabaseParameters};

mod cache;
mod collector;
mod gallery;

pub(super) fn new_profile(path: &Path) -> (Arc<DatabaseService>, DatasetSyncRuntime) {
    let db = Arc::new(DatabaseService::new(&path.join(DATABASE_FILE_NAME)).unwrap());
    vrcx_0_persistence::game_log::ensure_game_log_tables(&db).unwrap();
    if vrcx_0_persistence::read_vrcx0_schema_version(&db).unwrap() == 0 {
        vrcx_0_persistence::write_vrcx0_schema_version(
            &db,
            vrcx_0_persistence::VRCX0_SCHEMA_VERSION,
        )
        .unwrap();
    }
    let profile_backup = ProfileBackupRuntime::new(Arc::new(LocalProfileBackupPort::new(
        LocalProfileBackupDeps {
            app_data: path.to_owned(),
            control_dir: path.to_owned(),
            db: db.clone(),
            storage: Arc::new(StorageService::new(&path.join("VRCX-0.json")).unwrap()),
            event_bus: RuntimeEventBus::new(),
            tasks: TaskSupervisor::new(),
            background_jobs: RuntimeBackgroundJobs::new(),
            app_version: "2.36.0".into(),
        },
    )));
    let runtime = DatasetSyncRuntime::new(
        LocalDatasetReplica::new(db.clone()),
        RuntimeSyncEngine::new(),
        profile_backup,
        path,
        "2.36.0".into(),
        || {},
    );
    (db, runtime)
}

fn open(path: &Path) -> Connection {
    let db = Connection::open(path.join(DATABASE_FILE_NAME)).unwrap();
    db.busy_timeout(Duration::from_secs(4)).unwrap();
    db
}

fn count(db: &Connection, table: &str) -> u32 {
    assert!(table.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
        row.get(0)
    })
    .unwrap()
}

#[tokio::test]
async fn synced_numbers_refresh_only_after_successful_local_commit() {
    use std::sync::atomic::AtomicUsize;
    let root = tempfile::tempdir().unwrap();
    let (db, mut runtime) = new_profile(root.path());
    vrcx_0_persistence::realtime::ensure_realtime_tables(&db, "usrself").unwrap();
    let sql = open(root.path());
    sql.execute(
        "INSERT INTO usrself_friend_log_current VALUES ('usr_a','Alice','User',1)",
        [],
    )
    .unwrap();
    let after: Vec<_> = dataset::scan(&db)
        .unwrap()
        .rows
        .into_iter()
        .filter(|r| r.key.table.ends_with("_friend_log_current"))
        .collect();
    assert_eq!(after.len(), 1);
    sql.execute("UPDATE usrself_friend_log_current SET friend_number=2", [])
        .unwrap();
    let before: Vec<_> = dataset::scan(&db)
        .unwrap()
        .rows
        .into_iter()
        .filter(|r| r.key.table.ends_with("_friend_log_current"))
        .collect();
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    runtime.refresh_friend_numbers = Arc::new(move || {
        // Read through another connection to verify that the commit is visible.
        assert_eq!(
            vrcx_0_persistence::friends::friend_log_current_list(&db, "usr_self".into()).unwrap()
                [0]
            .friend_number,
            1
        );
        observed.fetch_add(1, Ordering::Relaxed);
    });
    assert!(matches!(
        runtime.apply(before.clone(), after.clone()).await.unwrap(),
        ApplyReport::Applied { changed: 1 }
    ));
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    assert!(matches!(
        runtime.apply(before, after).await.unwrap(),
        ApplyReport::PreconditionFailed { .. }
    ));
    assert_eq!(calls.load(Ordering::Relaxed), 1);
}

fn location(db: &Connection, time: &str, world: &str) {
    db.execute(
        "INSERT INTO gamelog_location(created_at,location,world_id,world_name,time)
         VALUES(?1,?2,?2,?2,120)",
        (time, world),
    )
    .unwrap();
}

const TEST_FEED: &str = "usrSyncfixture_feed_gps";
const TEST_FRIEND_LOG: &str = "usrSyncfixture_friend_log_history";
const TEST_BIO_FEED: &str = "usrSyncfixture_feed_bio";
const TEST_PROFILE_LOG: &str = "usrSyncfixture_self_profile_log";
const TEST_GROUP_NOTIFICATIONS: &str = "usrSyncfixture_app_notification_log";

fn friend_location(db: &Connection, time: &str) {
    db.execute(
        "INSERT INTO usrSyncfixture_feed_gps
           (created_at,user_id,display_name,location,world_name,previous_location,time)
         VALUES(?1,'usr_friend','Friend','wrld_test:2','Test','wrld_test:1',0)",
        [time],
    )
    .unwrap();
}

fn profile_changes(db: &Connection, time: &str, name: &str) {
    db.execute(
        "INSERT INTO usrSyncfixture_friend_log_history
           (created_at,type,user_id,display_name)
         VALUES(?1,'Unfriend','usr_friend',?2)",
        (time, name),
    )
    .unwrap();
    for sql in [
        "INSERT INTO usrSyncfixture_feed_bio
           (created_at,user_id,bio,previous_bio)
         VALUES(?1,'usr_friend','New bio','Old bio')",
        "INSERT INTO usrSyncfixture_self_profile_log
           (created_at,field,value,previous_value)
         VALUES(?1,'bio','New bio','Old bio')",
    ] {
        db.execute(sql, [time]).unwrap();
    }
    let message_params = serde_json::json!({ "sourceEventHash": "a".repeat(64) }).to_string();
    db.execute(
        "INSERT INTO usrSyncfixture_app_notification_log
           (id,created_at,type,subject_id,subject_name,message_key,message_params)
         VALUES(?1,?2,'groupChange','grp_test',?3,'notifications.group_left',?4)",
        (
            format!("groupChange:grp_test:{time}"),
            time,
            name,
            message_params,
        ),
    )
    .unwrap();
}

async fn enroll(runtime: &DatasetSyncRuntime, url: &str) -> DatasetPreview {
    let preview = runtime
        .connect(DatabaseConnectionInput {
            engine: DatabaseEngine::Postgresql,
            parameters: DatabaseParameters::ConnectionString { value: url.into() },
        })
        .await
        .unwrap();
    runtime
        .confirm_connect(preview.preview_token.clone(), preview.uploads)
        .await
        .unwrap();
    // A duplicated confirmation, for example after a lost IPC reply, is safe.
    assert!(matches!(
        runtime
            .confirm_connect(preview.preview_token.clone(), preview.uploads)
            .await
            .unwrap()
            .phase,
        DatasetPhase::Ready
    ));
    preview
}

async fn settle(runtime: &DatasetSyncRuntime) -> DatasetStatus {
    for _ in 0..32 {
        let result = runtime.sync_now().await.unwrap();
        assert!(result.last_error.is_none(), "{:?}", result.last_error);
        if result.pending == 0 {
            return result;
        }
    }
    panic!("sync did not finish")
}

#[tokio::test]
#[ignore = "requires a fresh PostgreSQL on localhost and optionally a VRCX-0 profile copy"]
async fn two_desktop_profiles_sync_all_data_and_restore_a_full_backup() {
    let url = std::env::var("VRCX_DATASET_DATABASE_URL").unwrap();
    let host = url::Url::parse(&url).unwrap();
    assert_eq!(host.host_str(), Some("127.0.0.1"));
    assert!(host.path().starts_with("/vrcx_dataset_desktop_test"));
    secrets::init_secrets(Some([82; 32]), false);

    let first_dir = tempfile::tempdir().unwrap();
    let second_dir = tempfile::tempdir().unwrap();
    if let Some(sample) = std::env::var_os("VRCX_DATASET_PROFILE_COPY") {
        let source =
            Connection::open_with_flags(sample, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .unwrap();
        source.busy_timeout(Duration::from_secs(10)).unwrap();
        source
            .execute(
                "VACUUM INTO ?1",
                [first_dir.path().join(DATABASE_FILE_NAME).to_str().unwrap()],
            )
            .unwrap();
    }
    let (first_db, first) = new_profile(first_dir.path());
    let (second_db, second) = new_profile(second_dir.path());
    let first_sql = open(first_dir.path());
    let second_sql = open(second_dir.path());
    let original_locations = count(&first_sql, "gamelog_location");
    for db in [&first_db, &second_db] {
        vrcx_0_persistence::realtime::ensure_realtime_tables(db, "usrSyncfixture").unwrap();
    }
    friend_location(&first_sql, "2026-12-18T10:00:00.000Z");
    friend_location(&second_sql, "2026-12-18T10:00:08.000Z");
    second_sql.execute("UPDATE usrSyncfixture_feed_gps SET time=1800000 WHERE created_at='2026-12-18T10:00:08.000Z'",[]).unwrap();
    profile_changes(&first_sql, "2026-12-18T10:00:00.100Z", "Current name");
    profile_changes(&second_sql, "2026-12-18T10:00:00.160Z", "Earlier name");

    let pre_remote = dataset::scan(&first_db).unwrap();
    assert!(
        pre_remote.unrecognized_tables.is_empty(),
        "{:?}",
        pre_remote.unrecognized_tables
    );

    location(&first_sql, "2026-12-18T10:00:00Z", "world_first");
    // Import the same room log plus a separate rejoin six seconds later.
    location(&second_sql, "2026-12-18T10:00:00Z", "world_first");
    location(&second_sql, "2026-12-18T10:00:06Z", "world_first");
    vrcx_0_persistence::memos::memo_save_world(
        &first_db,
        "world_first".into(),
        "First device".into(),
    )
    .unwrap();

    let first_preview = first
        .connect(DatabaseConnectionInput {
            engine: DatabaseEngine::Postgresql,
            parameters: DatabaseParameters::ConnectionString { value: url.clone() },
        })
        .await
        .unwrap();
    // Force the local journal open to fail after a successful PostgreSQL probe.
    std::fs::create_dir(&first.journal_path).unwrap();
    assert!(matches!(
        first
            .confirm_connect(first_preview.preview_token.clone(), first_preview.uploads)
            .await,
        Err(DatasetError::Journal)
    ));
    std::fs::remove_dir(&first.journal_path).unwrap();
    first
        .confirm_connect(first_preview.preview_token.clone(), first_preview.uploads)
        .await
        .unwrap();
    assert!(first_preview.local_records >= original_locations + 2);
    assert!(!first_preview.configured_remote);
    settle(&first).await;
    let second_preview = enroll(&second, &url).await;
    assert!(second_preview.configured_remote);

    // Simulate a crash between the checked profile write and the journal ACK.
    let journal = Connection::open(&second.journal_path).unwrap();
    journal
        .execute_batch(
            "CREATE TRIGGER fail_ack BEFORE DELETE ON outbox
             BEGIN SELECT RAISE(ABORT, 'simulated interruption after apply'); END;",
        )
        .unwrap();
    let interrupted = second.sync_now().await.unwrap();
    assert!(interrupted.last_error.is_some());
    assert_eq!(count(&journal, "event_aliases"), 0);
    assert!(count(&journal, "outbox") > 0);
    assert_eq!(
        second_sql
            .query_row(
                "SELECT count(*) FROM usrSyncfixture_feed_gps
                 WHERE created_at='2026-12-18T10:00:08.000Z'",
                [],
                |row| row.get::<_, u32>(0),
            )
            .unwrap(),
        0
    );

    journal.execute_batch("DROP TRIGGER fail_ack").unwrap();
    settle(&second).await;
    assert_eq!(count(&journal, "outbox"), 0);
    let original: String = journal
        .query_row(
            "SELECT source_row FROM event_aliases WHERE table_name=?1",
            [TEST_FEED],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&original).unwrap()["created_at"],
        "2026-12-18T10:00:08.000Z"
    );
    for table in [
        TEST_FRIEND_LOG,
        TEST_BIO_FEED,
        TEST_PROFILE_LOG,
        TEST_GROUP_NOTIFICATIONS,
    ] {
        let original: String = journal
            .query_row(
                "SELECT source_row FROM event_aliases WHERE table_name=?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&original).unwrap()["created_at"],
            "2026-12-18T10:00:00.160Z"
        );
    }
    drop(journal);
    friend_location(&second_sql, "2026-12-18T10:00:08.000000001Z");
    settle(&second).await;
    settle(&first).await;
    assert_eq!(
        count(&first_sql, "gamelog_location"),
        original_locations + 2
    );
    assert_eq!(
        count(&second_sql, "gamelog_location"),
        original_locations + 2
    );
    assert_eq!(count(&second_sql, "world_memos"), 1);
    for db in [&first_sql, &second_sql] {
        let times = db
            .prepare("SELECT created_at FROM usrSyncfixture_feed_gps ORDER BY julianday(created_at), created_at")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        assert_eq!(
            times,
            ["2026-12-18T10:00:00.000Z", "2026-12-18T10:00:08.000000001Z"]
        );
        assert_eq!(count(db, TEST_FEED), 2);
        assert_eq!(db.query_row("SELECT time FROM usrSyncfixture_feed_gps WHERE created_at='2026-12-18T10:00:00.000Z'",[],|r|r.get::<_,i64>(0)).unwrap(), 1800000);
        for table in [
            TEST_FRIEND_LOG,
            TEST_BIO_FEED,
            TEST_PROFILE_LOG,
            TEST_GROUP_NOTIFICATIONS,
        ] {
            assert_eq!(count(db, table), 1, "{table}");
        }
    }

    let mut left_snapshot = dataset::scan(&first_db).unwrap();
    left_snapshot
        .rows
        .retain(|row| first_preview.uploads.allows(&row.key.table));
    let right_snapshot = dataset::scan(&second_db).unwrap();
    assert_same_rows(&left_snapshot.rows, &right_snapshot.rows);

    first.disconnect().await.unwrap();
    first_sql
        .execute(
            "UPDATE world_memos SET memo='Offline edit' WHERE world_id='world_first'",
            [],
        )
        .unwrap();
    second_sql
        .execute(
            "UPDATE world_memos SET memo='Other device edit' WHERE world_id='world_first'",
            [],
        )
        .unwrap();
    settle(&second).await;
    assert!(matches!(
        first.sync_now().await.unwrap().phase,
        DatasetPhase::Unconfigured
    ));
    enroll(&first, &url).await;
    assert_eq!(settle(&first).await.conflicts, 1);
    let conflict = first.conflicts(0).await.unwrap().pop().unwrap();
    first
        .resolve(
            conflict.dataset,
            conflict.key,
            conflict.revision,
            DatasetResolution::Local,
        )
        .await
        .unwrap();
    settle(&second).await;
    assert_eq!(
        second_sql
            .query_row(
                "SELECT memo FROM world_memos WHERE world_id='world_first'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap(),
        "Offline edit"
    );

    first_sql
        .execute(
            "CREATE TABLE IF NOT EXISTS cookies (key TEXT PRIMARY KEY, value TEXT)",
            [],
        )
        .unwrap();
    first_sql
        .execute(
            "INSERT OR REPLACE INTO cookies(key,value) VALUES('test-cookie','local-only')",
            [],
        )
        .unwrap();
    let backup = first.create_backup().await.unwrap();
    assert!(first
        .backups()
        .await
        .unwrap()
        .iter()
        .any(|item| item.id == backup.id));
    let staged = second
        .stage_backup(backup.id)
        .await
        .unwrap()
        .validation
        .unwrap();
    assert!(second
        .profile_backup
        .request_restore(&staged.staged_sha256)
        .validation
        .is_some());
    drop(second_sql);
    drop(second);
    drop(second_db);

    let db_path = second_dir.path().join(DATABASE_FILE_NAME);
    let pending = consume_pending_profile_restore(second_dir.path(), &db_path)
        .unwrap()
        .unwrap();
    pending.finalize().unwrap();
    let restored = open(second_dir.path());
    assert_eq!(count(&restored, "gamelog_location"), original_locations + 2);
    assert_eq!(count(&restored, "world_memos"), 1);
    assert_eq!(count(&restored, TEST_FEED), 2);
    assert_eq!(count(&restored, "cookies"), 0);
    assert!(count(&first_sql, "cookies") > 0);
    let snapshot = dataset::scan_path(&db_path).unwrap();
    let mut current = dataset::scan(&first_db).unwrap();
    current
        .rows
        .retain(|row| first_preview.uploads.allows(&row.key.table));
    assert_same_rows(&current.rows, &snapshot.rows);
    eprintln!("Original SQLite had {} portable rows and {} game locations; verified second profile and restore",
        pre_remote.rows.len(), original_locations);
}

#[tokio::test]
#[ignore = "requires a fresh PostgreSQL test database on localhost"]
async fn profile_history_cloud_is_opt_in_and_preserves_real_rollbacks() {
    use vrcx_0_contracts::profile_history::{ProfileFieldObservation, ProfileHistoryField};
    use vrcx_0_core::OwnerId;

    const TABLE: &str = "dataset_sync_usrProfileFixture_profile_field_history";
    let url = std::env::var("VRCX_DATASET_DATABASE_URL").unwrap();
    let endpoint = url::Url::parse(&url).unwrap();
    assert_eq!(endpoint.host_str(), Some("127.0.0.1"));
    assert!(endpoint.path().starts_with("/vrcx_dataset_desktop_test"));
    secrets::init_secrets(Some([82; 32]), false);

    let left_dir = tempfile::tempdir().unwrap();
    let right_dir = tempfile::tempdir().unwrap();
    let (left_db, left) = new_profile(left_dir.path());
    let (right_db, right) = new_profile(right_dir.path());
    let left_sql = open(left_dir.path());
    let right_sql = open(right_dir.path());
    let owner = OwnerId::new("usr_ProfileFixture");

    let record = |db: &DatabaseService, time: &str, value: &str| {
        vrcx_0_persistence::profile_history::observe_profile_fields(
            db,
            &owner,
            &ProfileFieldObservation {
                user_id: "usr_friend".into(),
                observed_at: format!("2026-12-11T10:00:{time}Z"),
                fields: vec![(ProfileHistoryField::Pronouns, serde_json::json!(value))],
            },
        )
        .unwrap();
    };

    use vrcx_0_persistence::assistant::{
        assistant_message_insert, assistant_session_messages_load, assistant_session_upsert,
    };
    let other_account = OwnerId::new("usr_AnotherAccount");
    assistant_session_upsert(
        &left_db,
        &other_account,
        "session",
        "private title",
        "t0",
        "t1",
    )
    .unwrap();
    assistant_message_insert(
        &left_db,
        "msg1",
        "session",
        1,
        "user",
        "private message",
        "t1",
    )
    .unwrap();
    record(&left_db, "00.000", "A");
    record(&left_db, "10.000", "B");
    let preview = enroll(&left, &url).await;
    let other = preview
        .accounts
        .iter()
        .find(|r| r.account.as_deref() == Some("usr_AnotherAccount"))
        .unwrap();
    assert_eq!(
        (
            other.sessions,
            other.messages,
            other.selected(preview.uploads)
        ),
        (1, 1, 0)
    );
    enroll(&right, &url).await;
    settle(&left).await;
    settle(&right).await;
    assert_eq!(count(&left_sql, TABLE), 1);
    let history_exists: bool = right_sql
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)",
            [TABLE],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!history_exists);
    let messages =
        || assistant_session_messages_load(&right_db, &other_account, "session").unwrap();
    assert!(messages().is_empty());
    left.set_uploads(DatasetUploads {
        assistant: true,
        ..Default::default()
    })
    .await
    .unwrap();
    settle(&left).await;
    settle(&right).await;
    assert_eq!(messages()[0].content, "private message");
    left.set_uploads(DatasetUploads::default()).await.unwrap();
    assistant_message_insert(
        &left_db,
        "msg2",
        "session",
        2,
        "assistant",
        "do not send",
        "t2",
    )
    .unwrap();
    settle(&left).await;
    settle(&right).await;
    assert_eq!(messages().len(), 1);

    record(&right_db, "01.000", "A");
    record(&right_db, "11.000", "B");
    assert!(
        left.set_uploads(DatasetUploads {
            profile_history: true,
            ..Default::default()
        })
        .await
        .unwrap()
        .uploads
        .profile_history
    );
    settle(&left).await;
    assert!(
        right
            .set_uploads(DatasetUploads {
                profile_history: true,
                ..Default::default()
            })
            .await
            .unwrap()
            .uploads
            .profile_history
    );
    settle(&right).await;
    settle(&left).await;
    assert_eq!(count(&left_sql, TABLE), 1);
    assert_eq!(count(&right_sql, TABLE), 1);

    left.pause(true).await.unwrap();
    record(&left_db, "12.000", "A");
    record(&left_db, "13.000", "B");
    settle(&right).await;
    assert_eq!(count(&left_sql, TABLE), 3);
    assert_eq!(count(&right_sql, TABLE), 1);
    left.pause(false).await.unwrap();
    settle(&left).await;
    settle(&right).await;
    assert_eq!(count(&left_sql, TABLE), 3);
    assert_eq!(count(&right_sql, TABLE), 3);
    left.set_uploads(DatasetUploads::default()).await.unwrap();
    left.disconnect().await.unwrap();
    assert!(!enroll(&left, &url).await.uploads.profile_history);
    record(&left_db, "14.000", "C");
    settle(&left).await;
    settle(&right).await;
    assert_eq!(count(&left_sql, TABLE), 4);
    assert_eq!(count(&right_sql, TABLE), 3);
}

#[tokio::test]
#[ignore = "requires a fresh PostgreSQL test database on localhost"]
async fn manual_dedup_removes_existing_and_unsynced_copies_and_replays_retirements() {
    use vrcx_0_sync_protocol::dataset::{DatasetMutation, DatasetPushResult};

    let url = std::env::var("VRCX_DATASET_DATABASE_URL").unwrap();
    let address = url::Url::parse(&url).unwrap();
    assert_eq!(address.host_str(), Some("127.0.0.1"));
    assert!(address.path().starts_with("/vrcx_dataset_desktop_test"));
    secrets::init_secrets(Some([82; 32]), false);

    let left_dir = tempfile::tempdir().unwrap();
    let right_dir = tempfile::tempdir().unwrap();
    let stale_dir = tempfile::tempdir().unwrap();
    let edited_dir = tempfile::tempdir().unwrap();
    let (left_db, left) = new_profile(left_dir.path());
    let (_, right) = new_profile(right_dir.path());
    let (stale_db, stale_device) = new_profile(stale_dir.path());
    let (edited_db, edited_device) = new_profile(edited_dir.path());
    for db in [&left_db, &stale_db, &edited_db] {
        vrcx_0_persistence::realtime::ensure_realtime_tables(db, "usrSyncfixture").unwrap();
    }
    let left_sql = open(left_dir.path());
    let right_sql = open(right_dir.path());
    let stale_sql = open(stale_dir.path());
    friend_location(&left_sql, "2026-12-11T10:00:00.000Z");
    friend_location(&left_sql, "2026-12-11T10:00:00.100Z");
    friend_location(&stale_sql, "2026-12-11T10:00:00.100Z");
    enroll(&left, &url).await;
    enroll(&right, &url).await;

    let (_, binding, remote) = left.active().unwrap();
    let old_rows: Vec<_> = dataset::scan(&left_db)
        .unwrap()
        .rows
        .into_iter()
        .filter(|row| row.key.table == TEST_FEED)
        .map(|row| DatasetMutation {
            operation_id: uuid::Uuid::new_v4().to_string(),
            row,
            source_id: None,
            base_revision: 0,
        })
        .collect();
    let imported = remote
        .backend
        .push(&binding.workspace, &old_rows, &[])
        .await
        .unwrap();
    assert!(imported
        .iter()
        .all(|outcome| matches!(outcome, DatasetPushResult::Applied(_))));
    settle(&left).await;
    settle(&right).await;
    assert_eq!(count(&right_sql, TEST_FEED), 2);

    friend_location(&left_sql, "2026-12-11T10:01:00.000Z");
    friend_location(&left_sql, "2026-12-11T10:01:00.200Z");
    for time in [
        "2026-12-11T10:02:00.000Z",
        "2026-12-11T10:02:00.100Z",
        "2026-12-11T10:02:00.200Z",
    ] {
        friend_location(&left_sql, time);
    }
    left_sql.execute(
        "UPDATE usrSyncfixture_feed_gps SET previous_location='wrld_test:2',location='wrld_test:1' WHERE created_at='2026-12-11T10:02:00.100Z'",
        [],
    ).unwrap();

    let preview = left.preview_dedup().await.unwrap();
    assert_eq!((preview.total, preview.local, preview.remote), (2, 2, 1));
    assert_eq!(count(&left_sql, TEST_FEED), 7);
    assert!(!left_dir.path().join("dedup-backups").exists());

    left_sql.execute(
        "UPDATE usrSyncfixture_feed_gps SET world_name='different' WHERE created_at='2026-12-11T10:01:00.200Z'",
        [],
    ).unwrap();
    assert!(left.confirm_dedup(preview.token, vec![0, 1]).await.is_err());
    assert_eq!(count(&left_sql, TEST_FEED), 7);

    left_sql.execute(
        "UPDATE usrSyncfixture_feed_gps SET world_name='Test' WHERE created_at='2026-12-11T10:01:00.200Z'",
        [],
    ).unwrap();
    let preview = left.preview_dedup().await.unwrap();
    let result = left.confirm_dedup(preview.token, vec![0, 1]).await.unwrap();
    assert_eq!((result.total, result.local, result.remote), (2, 2, 1));
    assert!(!result.pending_local);
    assert_eq!(count(&left_sql, TEST_FEED), 5);
    assert_eq!(
        std::fs::read_dir(left_dir.path().join("dedup-backups"))
            .unwrap()
            .count(),
        1
    );
    assert_eq!(left.preview_dedup().await.unwrap().total, 0);

    settle(&left).await;
    assert_eq!(settle(&right).await.conflicts, 0);
    assert_eq!(count(&right_sql, TEST_FEED), 5);

    enroll(&stale_device, &url).await;
    assert_eq!(settle(&stale_device).await.conflicts, 0);
    assert_eq!(count(&stale_sql, TEST_FEED), 5);

    let edited_sql = open(edited_dir.path());
    friend_location(&edited_sql, "2026-12-11T10:00:00.100Z");
    edited_sql
        .execute(
            "UPDATE usrSyncfixture_feed_gps SET world_name='device-specific edit'",
            [],
        )
        .unwrap();
    enroll(&edited_device, &url).await;
    assert_eq!(settle(&edited_device).await.conflicts, 1);
    assert_eq!(count(&edited_sql, TEST_FEED), 6);
}

fn assert_same_rows(
    expected: &[vrcx_0_sync_protocol::dataset::DatasetRow],
    actual: &[vrcx_0_sync_protocol::dataset::DatasetRow],
) {
    let mismatch = expected
        .iter()
        .zip(actual)
        .find(|(left, right)| left != right);
    assert!(
        mismatch.is_none(),
        "different rows in table {:?}",
        mismatch.map(|(left, _)| &left.key.table)
    );
    assert_eq!(
        expected.len(),
        actual.len(),
        "portable record counts differ"
    );
}

#[tokio::test]
#[ignore = "requires a fresh PostgreSQL test database on localhost"]
async fn browse_merge_recovery_keeps_new_clicks_and_applies_each_increment_once() {
    let url = std::env::var("VRCX_DATASET_DATABASE_URL").unwrap();
    let parsed = url::Url::parse(&url).unwrap();
    assert_eq!(parsed.host_str(), Some("127.0.0.1"));
    assert!(parsed.path().starts_with("/vrcx_dataset_desktop_test"));
    secrets::init_secrets(Some([82; 32]), false);

    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (first_db, first) = new_profile(a.path());
    let (_, second) = new_profile(b.path());
    vrcx_0_persistence::browse_history::browse_history_record(
        &first_db,
        serde_json::from_value(serde_json::json!({
            "ownerUserId": "owner", "entityKind": "user", "entityId": "shared",
            "title": "Profile", "imageUrl": "image"
        }))
        .unwrap(),
    )
    .unwrap();
    vrcx_0_persistence::realtime::ensure_realtime_tables(&first_db, "usrSyncfixture").unwrap();
    let first_sql = open(a.path());
    let second_sql = open(b.path());
    first_sql.execute_batch(
        "CREATE TABLE usrSyncfixture_profile_bio (
            user_id TEXT PRIMARY KEY, bio TEXT NOT NULL, checked_at TEXT NOT NULL, bio_links TEXT NOT NULL
         );
         INSERT INTO usrSyncfixture_profile_bio VALUES ('shared','Same bio','2026-12-09T12:00:00Z','[]');
         INSERT INTO usrSyncfixture_notifications_v2(id,message,seen,expires_at)
         VALUES ('shared','Same notification',1,'2020-01-01T00:00:00Z');",
    ).unwrap();
    first_sql
        .execute(
            "UPDATE browse_history SET first_viewed_at='2026-12-09T10:00:00Z',
         last_viewed_at='2026-12-09T12:00:00Z',view_count=4 WHERE entity_id='shared'",
            [],
        )
        .unwrap();

    enroll(&first, &url).await;
    settle(&first).await;
    enroll(&second, &url).await;
    settle(&second).await;

    let browser = |db: &Connection, value: u32, timestamp: &str| {
        db.execute(
            "UPDATE browse_history SET view_count=?1,last_viewed_at=?2 WHERE entity_id='shared'",
            rusqlite::params![value, timestamp],
        )
        .unwrap();
    };
    let visits = |db: &Connection| {
        db.query_row(
            "SELECT view_count FROM browse_history WHERE entity_id='shared'",
            [],
            |row| row.get::<_, u32>(0),
        )
        .unwrap()
    };
    browser(&first_sql, 13, "2026-12-10T13:00:00Z");
    browser(&second_sql, 6, "2026-12-10T12:00:00Z");
    first_sql.execute_batch(
        "UPDATE usrSyncfixture_profile_bio SET checked_at='2026-12-10T13:00:00Z';
         UPDATE usrSyncfixture_notifications_v2 SET expires_at='2020-01-01T00:00:02Z';
         INSERT INTO browse_history (owner_user_id,entity_kind,entity_id,title,image_url,first_viewed_at,last_viewed_at,view_count)
         VALUES ('owner','user','separate','Profile','image','2026-12-10T10:00:00Z','2026-12-10T11:00:00Z',2);",
    ).unwrap();
    second_sql.execute_batch(
        "UPDATE usrSyncfixture_profile_bio SET checked_at='2026-12-10T14:00:00Z';
         UPDATE usrSyncfixture_notifications_v2 SET expires_at='2020-01-01T00:00:01Z';
         INSERT INTO browse_history (owner_user_id,entity_kind,entity_id,title,image_url,first_viewed_at,last_viewed_at,view_count)
         VALUES ('owner','user','separate','Profile','image','2026-12-10T12:00:00Z','2026-12-10T12:00:00Z',1);",
    ).unwrap();
    settle(&first).await;
    let journal = Connection::open(&second.journal_path).unwrap();
    journal
        .execute_batch(
            "CREATE TRIGGER interrupt_merge_ack BEFORE DELETE ON pending_merge
         BEGIN SELECT RAISE(ABORT, 'simulated crash after SQLite apply'); END;",
        )
        .unwrap();

    let interrupted = second.sync_now().await.unwrap();
    assert!(interrupted.last_error.is_some());
    assert_eq!(visits(&second_sql), 15);
    assert_eq!(count(&journal, "pending_merge"), 1);
    browser(&second_sql, 16, "2026-12-10T14:00:00Z");
    browser(&first_sql, 17, "2026-12-10T15:00:00Z");
    settle(&first).await;
    journal
        .execute_batch(
            "DROP TRIGGER interrupt_merge_ack;
         CREATE TRIGGER interrupt_push_ack BEFORE DELETE ON outbox
         BEGIN SELECT RAISE(ABORT, 'simulated interruption after PostgreSQL commit'); END;",
        )
        .unwrap();

    let interrupted = second.sync_now().await.unwrap();
    assert!(interrupted.last_error.is_some());
    assert_eq!(visits(&second_sql), 20);
    assert_eq!(count(&journal, "pending_merge"), 0);
    assert_eq!(count(&journal, "outbox"), 3);
    journal
        .execute_batch("DROP TRIGGER interrupt_push_ack")
        .unwrap();
    assert_eq!(settle(&second).await.conflicts, 1);
    assert_eq!(count(&journal, "outbox"), 0);
    settle(&first).await;
    assert_eq!(visits(&first_sql), 20);
    assert_eq!(visits(&second_sql), 20);
    for db in [&first_sql, &second_sql] {
        let checked_at: String = db
            .query_row(
                "SELECT checked_at FROM usrSyncfixture_profile_bio WHERE user_id='shared'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let expires_at: String = db
            .query_row(
                "SELECT expires_at FROM usrSyncfixture_notifications_v2 WHERE id='shared'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(checked_at, "2026-12-10T14:00:00Z");
        assert_eq!(expires_at, "2020-01-01T00:00:01Z");
    }

    // Clearing a device doesn't delete a remote counter. A fresh local
    // history has no common baseline, even if its first timestamp matches.
    browser(&second_sql, 21, "2026-12-10T16:00:00Z");
    first_sql
        .execute("DELETE FROM browse_history WHERE entity_id='shared'", [])
        .unwrap();
    settle(&first).await;
    first_sql.execute(
        "INSERT INTO browse_history (owner_user_id,entity_kind,entity_id,title,image_url,first_viewed_at,last_viewed_at,view_count)
         VALUES ('owner','user','shared','Profile','image','2026-12-09T10:00:00Z','2026-12-10T17:00:00Z',22)", [],
    ).unwrap();
    assert!(settle(&first).await.conflicts > 0);
    assert_eq!(settle(&second).await.conflicts, 1);
    assert_eq!(visits(&first_sql), 22);
    assert_eq!(visits(&second_sql), 21);
}

#[tokio::test]
#[ignore = "requires a fresh PostgreSQL test database on localhost"]
async fn filtered_clear_and_retention_are_local() {
    use vrcx_0_persistence::browse_history::{browse_history_clear, browse_history_record};
    let url = std::env::var("VRCX_DATASET_DATABASE_URL").unwrap();
    let parsed = url::Url::parse(&url).unwrap();
    assert_eq!(parsed.host_str(), Some("127.0.0.1"));
    assert!(parsed.path().starts_with("/vrcx_dataset_desktop_test"));
    secrets::init_secrets(Some([82; 32]), false);
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let (db, first) = new_profile(a.path());
    let (_, second) = new_profile(b.path());
    for name in ["alpha", "beta", "gamma"] {
        browse_history_record(
            &db,
            serde_json::from_value(serde_json::json!({
                "ownerUserId":"usr_owner","entityKind":"world","entityId":name,"title":name
            }))
            .unwrap(),
        )
        .unwrap();
    }
    vrcx_0_persistence::realtime::ensure_realtime_tables(&db, "usrowner").unwrap();
    let sql = open(a.path());
    sql.execute_batch("INSERT INTO usrowner_feed_avatar(created_at,user_id,current_avatar_image_url) VALUES ('2001-01-01T00:00:00Z','usr_friend','image')").unwrap();
    enroll(&first, &url).await;
    settle(&first).await;
    enroll(&second, &url).await;
    settle(&second).await;
    let remote = open(b.path());
    assert_eq!(count(&remote, "browse_history"), 3);
    assert_eq!(count(&remote, "usrowner_feed_avatar"), 1);
    assert_eq!(
        browse_history_clear(
            &db,
            serde_json::from_value(serde_json::json!({
              "ownerUserId":"usr_owner","entityKind":"world","search":"alpha"
            }))
            .unwrap()
        )
        .unwrap(),
        1
    );
    sql.execute("DELETE FROM usrowner_feed_avatar", []).unwrap();
    settle(&first).await;
    settle(&second).await;
    settle(&first).await;
    assert_eq!(count(&sql, "browse_history"), 2);
    assert_eq!(count(&remote, "browse_history"), 3);
    assert_eq!(count(&sql, "usrowner_feed_avatar"), 0);
    assert_eq!(count(&remote, "usrowner_feed_avatar"), 1);

    // A changed copy on the other device still arrives after a local purge.
    remote
        .execute(
            "UPDATE browse_history SET view_count=5 WHERE entity_id IN ('alpha','beta','gamma')",
            [],
        )
        .unwrap();
    settle(&second).await;
    settle(&first).await;
    let visits = |db: &Connection, id: &str| {
        db.query_row(
            "SELECT view_count FROM browse_history WHERE entity_id=?1",
            [id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    assert_eq!(visits(&sql, "alpha"), 5);

    // No scan between the local clear and the next visit. Beta has no
    // concurrent edit. Gamma also gets another visit from the other device.
    for name in ["beta", "gamma"] {
        sql.execute("DELETE FROM browse_history WHERE entity_id=?1", [name])
            .unwrap();
        browse_history_record(
            &db,
            serde_json::from_value(serde_json::json!({
                "ownerUserId":"usr_owner","entityKind":"world","entityId":name,"title":name
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(visits(&sql, name), 1);
    }
    remote
        .execute(
            "UPDATE browse_history SET view_count=6 WHERE entity_id='gamma'",
            [],
        )
        .unwrap();
    settle(&second).await;
    assert_eq!(settle(&first).await.conflicts, 2);
    settle(&second).await;
    assert_eq!(visits(&remote, "beta"), 5);
    assert_eq!(visits(&remote, "gamma"), 6);
    let beta = first
        .conflicts(0)
        .await
        .unwrap()
        .into_iter()
        .find(|row| row.label.as_deref() == Some("beta"))
        .unwrap();
    first
        .resolve(
            beta.dataset,
            beta.key,
            beta.revision,
            DatasetResolution::Local,
        )
        .await
        .unwrap();
    settle(&second).await;
    assert_eq!(visits(&remote, "beta"), 1);
    assert_eq!(visits(&remote, "gamma"), 6);
}
