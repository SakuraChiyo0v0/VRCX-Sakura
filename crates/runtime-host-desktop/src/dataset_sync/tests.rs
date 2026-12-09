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

fn new_profile(path: &Path) -> (Arc<DatabaseService>, DatasetSyncRuntime) {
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
        profile_backup,
        path,
        "2.36.0".into(),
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
        .confirm_connect(preview.preview_token.clone())
        .await
        .unwrap();
    // A duplicated confirmation, for example after a lost IPC reply, is safe.
    assert!(matches!(
        runtime
            .confirm_connect(preview.preview_token.clone())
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
            .confirm_connect(first_preview.preview_token.clone())
            .await,
        Err(DatasetError::Journal)
    ));
    std::fs::remove_dir(&first.journal_path).unwrap();
    first
        .confirm_connect(first_preview.preview_token.clone())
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
        for table in [
            TEST_FRIEND_LOG,
            TEST_BIO_FEED,
            TEST_PROFILE_LOG,
            TEST_GROUP_NOTIFICATIONS,
        ] {
            assert_eq!(count(db, table), 1, "{table}");
        }
    }

    let left_snapshot = dataset::scan(&first_db).unwrap();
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
    let conflict = first.conflicts().await.unwrap().pop().unwrap();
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
    let current = dataset::scan(&first_db).unwrap();
    assert_same_rows(&current.rows, &snapshot.rows);
    eprintln!("Original SQLite had {} portable rows and {} game locations; verified second profile and restore",
        pre_remote.rows.len(), original_locations);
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
