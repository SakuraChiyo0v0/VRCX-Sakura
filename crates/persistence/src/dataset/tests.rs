use std::path::{Path, PathBuf};

use rusqlite::Connection;
use uuid::Uuid;

use crate::common::ParamsBuilder;
use crate::{
    database::schema::ensure_global_store_tables, maintenance::ensure_required_database_schema,
};

use super::*;

struct TempProfile(PathBuf);

impl TempProfile {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("vrcx-dataset-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn db(&self, name: &str) -> DatabaseService {
        DatabaseService::new(&self.0.join(name)).unwrap()
    }

    fn staged(&self) -> PathBuf {
        self.0.join("staged.sqlite3")
    }
}

impl Drop for TempProfile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn execute(db: &DatabaseService, sql: &str) {
    db.execute_non_query(sql, &Default::default()).unwrap();
}

fn new_rows(rows: &[DatasetRow]) -> Vec<DatasetRow> {
    rows.iter()
        .map(|row| DatasetRow {
            key: row.key.clone(),
            row: None,
        })
        .collect()
}

fn rows(db: &DatabaseService, table: &str) -> Vec<DatasetRow> {
    scan(db)
        .unwrap()
        .rows
        .into_iter()
        .filter(|row| row.key.table == table)
        .collect()
}

fn read_row(db: &DatabaseService, sql: &str) -> Vec<Vec<serde_json::Value>> {
    db.execute(sql, &Default::default()).unwrap()
}

#[test]
fn game_events_with_the_same_sqlite_id_do_not_overwrite_each_other() {
    let temp = TempProfile::new();
    let a = temp.db("a.sqlite3");
    let b = temp.db("b.sqlite3");
    for (db, user, location) in [(&a, "usr_a", "wrld_a:1"), (&b, "usr_b", "wrld_b:1")] {
        ensure_required_database_schema(db).unwrap();
        db.execute_non_query(
            "INSERT INTO owners (id, user_id) VALUES (1, @user)",
            &ParamsBuilder::new().set("user", user).build(),
        )
        .unwrap();
        db.execute_non_query(
            "INSERT INTO gamelog_location (id, created_at, owner_id, location)
             VALUES (1, '2026-12-01T00:00:00.000Z', 1, @location)",
            &ParamsBuilder::new().set("location", location).build(),
        )
        .unwrap();
    }
    let from_a = rows(&a, "gamelog_location");
    let from_b = rows(&b, "gamelog_location");
    assert_ne!(from_a[0].key, from_b[0].key);
    assert!(!from_a[0].row.as_deref().unwrap().contains("\"id\":"));
    assert_eq!(
        apply(&b, &new_rows(&from_a), &from_a).unwrap(),
        ApplyReport::Applied { changed: 1 }
    );
    let associations = read_row(&b, "SELECT l.id, o.user_id FROM gamelog_location l JOIN owners o ON o.id = l.owner_id ORDER BY l.id");
    assert_eq!(
        associations[0],
        [serde_json::json!(1), serde_json::json!("usr_b")]
    );
    assert_eq!(
        associations[1],
        [serde_json::json!(2), serde_json::json!("usr_a")]
    );
    assert!(rows(&b, "gamelog_location").contains(&from_a[0]));
    let deletion = new_rows(&from_a);
    assert_eq!(
        apply(&b, &from_a, &deletion).unwrap(),
        ApplyReport::Applied { changed: 1 }
    );
    assert_eq!(rows(&b, "gamelog_location"), from_b);
}

#[test]
fn group_items_use_portable_owner_and_group_identity() {
    let temp = TempProfile::new();
    let a = temp.db("favorites-a.sqlite3");
    let b = temp.db("favorites-b.sqlite3");
    for db in [&a, &b] {
        ensure_global_store_tables(db).unwrap();
    }
    execute(&a, "INSERT INTO owners VALUES (1, 'usr_new')");
    execute(
        &a,
        "INSERT INTO vrcx0_favorite_group VALUES (1, 'friend', 1, 'Favorite A', 0, 'stamp')",
    );
    execute(
        &a,
        "INSERT INTO vrcx0_favorite_item VALUES (1, 1, 'usr_contact_a', 0, 'stamp')",
    );
    execute(&b, "INSERT INTO owners VALUES (1, 'usr_existing')");
    execute(
        &b,
        "INSERT INTO vrcx0_favorite_group VALUES (1, 'friend', 1, 'Favorite B', 0, 'stamp')",
    );
    execute(
        &b,
        "INSERT INTO vrcx0_favorite_item VALUES (1, 1, 'usr_contact_b', 0, 'stamp')",
    );
    let mut input = rows(&a, "vrcx0_favorite_item");
    let missing = apply(&b, &new_rows(&input), &input).unwrap();
    assert_eq!(
        missing,
        ApplyReport::MissingDependency {
            key: input[0].key.clone()
        }
    );
    input.extend(rows(&a, "vrcx0_favorite_group"));
    assert_eq!(
        apply(&b, &new_rows(&input), &input).unwrap(),
        ApplyReport::Applied { changed: 2 }
    );
    let associations = read_row(&b,
        "SELECT g.id, o.user_id, i.entity_id FROM vrcx0_favorite_item i
         JOIN vrcx0_favorite_group g ON g.id = i.group_id JOIN owners o ON g.owner_id = o.id ORDER BY g.id");
    assert_eq!(
        associations[0],
        [
            serde_json::json!(1),
            serde_json::json!("usr_existing"),
            serde_json::json!("usr_contact_b")
        ]
    );
    assert_eq!(
        associations[1],
        [
            serde_json::json!(2),
            serde_json::json!("usr_new"),
            serde_json::json!("usr_contact_a")
        ]
    );
}

#[test]
fn applying_one_batch_preserves_a_concurrent_local_edit_and_prevents_partial_changes() {
    let temp = TempProfile::new();
    let source = temp.db("source.sqlite3");
    let target = temp.db("target.sqlite3");
    for db in [&source, &target] {
        ensure_global_store_tables(db).unwrap();
        execute(
            db,
            "INSERT INTO world_memos VALUES ('wrld_a', 'stamp', 'initial')",
        );
    }
    let expected = rows(&target, "world_memos");
    execute(
        &source,
        "UPDATE world_memos SET memo = 'remote' WHERE world_id = 'wrld_a'",
    );
    execute(
        &source,
        "INSERT INTO avatar_tags VALUES ('avtr_x', 'shared tag', 'red')",
    );
    execute(
        &target,
        "UPDATE world_memos SET memo = 'edited locally' WHERE world_id = 'wrld_a'",
    );
    let mut desired = rows(&source, "world_memos");
    let extra = rows(&source, "avatar_tags");
    desired.extend(extra.clone());
    let mut expected_batch = expected.clone();
    expected_batch.extend(new_rows(&extra));
    assert_eq!(
        apply(&target, &expected_batch, &desired).unwrap(),
        ApplyReport::PreconditionFailed {
            key: expected[0].key.clone()
        }
    );
    assert!(rows(&target, "avatar_tags").is_empty());
    assert_eq!(
        read_row(&target, "SELECT memo FROM world_memos"),
        vec![vec![serde_json::json!("edited locally")]]
    );
}

#[test]
fn fresh_profiles_create_account_tables_and_receive_screenshot_fingerprints_without_paths() {
    let temp = TempProfile::new();
    let source = temp.db("source-account.sqlite3");
    let target = temp.db("target-account.sqlite3");
    crate::database::schema::ensure_user_store_tables(&source, "usrfriend").unwrap();
    ensure_global_store_tables(&source).unwrap();
    execute(
        &source,
        "INSERT INTO usrfriend_feed_gps VALUES (7, 'stamp', 'usr_other', 'person',
        'wrld_here:1', 'world', NULL, 0, '')",
    );
    let hash = "a".repeat(64);
    crate::screenshot_favorites::add_screenshot_favorite(
        &source,
        "C:\\device-only\\image.png",
        16,
        &hash,
    )
    .unwrap();
    let snapshot = scan(&source).unwrap().rows;
    assert_eq!(snapshot.len(), 2);
    assert!(snapshot
        .iter()
        .all(|row| !row.row.as_deref().unwrap().contains("device-only")));
    assert_eq!(
        apply(&target, &new_rows(&snapshot), &snapshot).unwrap(),
        ApplyReport::Applied { changed: 2 }
    );
    assert_eq!(scan(&target).unwrap().rows, snapshot);
    let records = crate::screenshot_favorites::list_screenshot_favorites(&target).unwrap();
    assert_eq!(records[0].sha256, hash);
    assert!(records[0].path.starts_with("vrcx-sync-missing:"));
}

fn database_contains(path: &Path, secret: &[u8]) -> bool {
    std::fs::read(path)
        .unwrap()
        .windows(secret.len())
        .any(|bytes| bytes == secret)
}

#[test]
fn backup_sanitizes_device_data_without_editing_the_source_or_discarding_history() {
    let temp = TempProfile::new();
    let path = temp.staged();
    let db = DatabaseService::new(&path).unwrap();
    assert!(profile_id(&db).unwrap().is_none());
    let prior = ensure_profile_id(&db).unwrap();
    assert_eq!(profile_id(&db).unwrap().as_deref(), Some(prior.as_str()));
    assert_ne!(renew_profile_id(&db).unwrap(), prior);

    crate::config::set_string(&db, "appLanguage", "zh_CN").unwrap();
    crate::config::set_string(&db, "privateKey", "secret-test-key-never-upload").unwrap();
    ensure_global_store_tables(&db).unwrap();
    execute(
        &db,
        "CREATE TABLE cookies (key TEXT PRIMARY KEY, value TEXT)",
    );
    execute(
        &db,
        "INSERT INTO cookies VALUES ('credential', 'secret-test-cookie-never-upload')",
    );
    execute(
        &db,
        "INSERT INTO memos VALUES ('usr_a', 'stamp', 'keep business history')",
    );
    let hash = "c".repeat(64);
    crate::screenshot_favorites::add_screenshot_favorite(
        &db,
        "C:\\device-only\\image.png",
        1,
        &hash,
    )
    .unwrap();
    let clone = temp.0.join("archive.sqlite3");
    db.vacuum_into(&clone).unwrap();
    assert!(database_contains(
        &clone,
        b"secret-test-cookie-never-upload"
    ));
    sanitize_backup_snapshot(&clone, DatasetUploads::default()).unwrap();
    for value in [
        b"secret-test-cookie-never-upload".as_slice(),
        b"secret-test-key-never-upload",
        b"device-only",
    ] {
        assert!(!database_contains(&clone, value));
    }
    let clean = scan_path(&clone).unwrap();
    assert!(clean.rows.iter().any(|record| record.key.table == "memos"));
    assert!(clean
        .rows
        .iter()
        .any(|record| record.key.table == "configs"));
    let connection = Connection::open(&clone).unwrap();
    assert!(!schema::table_exists(&connection, "dataset_sync_local_meta").unwrap());
    assert_eq!(
        read_row(&db, "SELECT count(*) FROM cookies"),
        vec![vec![serde_json::json!(1)]]
    );
}

#[test]
fn game_log_revision_is_a_local_counter_and_never_an_unknown_table() {
    let temp = TempProfile::new();
    let db = temp.db("revision.sqlite3");
    ensure_required_database_schema(&db).unwrap();
    assert!(!read_row(&db, "SELECT value FROM gamelog_revision").is_empty());
    let snapshot = scan(&db).unwrap();
    assert!(snapshot.unrecognized_tables.is_empty());
    assert!(!snapshot
        .rows
        .iter()
        .any(|r| r.key.table == "gamelog_revision"));
}

#[test]
fn unknown_tables_are_reported_instead_of_reading_their_contents() {
    let temp = TempProfile::new();
    let db = temp.db("unknown.sqlite3");
    execute(
        &db,
        "CREATE TABLE unclassified_feature (id TEXT PRIMARY KEY)",
    );
    execute(&db, "INSERT INTO unclassified_feature VALUES ('data')");
    let snapshot = scan(&db).unwrap();
    assert!(snapshot.rows.is_empty());
    assert_eq!(snapshot.unrecognized_tables, ["unclassified_feature"]);
}

#[test]
fn scan_coalesces_duplicate_feed_observations_and_keeps_maximum_duration() {
    let temp = TempProfile::new();
    let db = temp.db("feed-duplicates.sqlite3");
    crate::database::schema::ensure_user_store_tables(&db, "usrfriend").unwrap();
    execute(
        &db,
        "INSERT INTO usrfriend_feed_gps VALUES
        (1, 'stamp', 'usr_other', 'person', 'wrld_here:1', 'world', NULL, 3, ''),
        (2, 'stamp', 'usr_other', 'person', 'wrld_here:1', 'world', NULL, 7, ''),
        (3, 'stamp', 'usr_other', 'person', 'wrld_here:2', 'world', NULL, 8, '')",
    );
    let feed = rows(&db, "usrfriend_feed_gps");
    assert_eq!(feed.len(), 2);
    assert_eq!(
        feed.iter()
            .filter(|record| record.row.as_deref().unwrap().contains("\"time\":7"))
            .count(),
        1
    );
    assert_eq!(
        feed.iter()
            .filter(|record| record.row.as_deref().unwrap().contains("\"time\":8"))
            .count(),
        1
    );
}

#[test]
fn account_preview_and_backup_respect_scope_without_removing_source_data() {
    let temp = TempProfile::new();
    let db = temp.db("scope-test.sqlite3");
    ensure_global_store_tables(&db).unwrap();
    crate::database::schema::ensure_assistant_tables(&db).unwrap();
    execute(
        &db,
        "CREATE TABLE IF NOT EXISTS owners (id INTEGER PRIMARY KEY,user_id TEXT UNIQUE)",
    );
    execute(
        &db,
        "INSERT INTO owners(id,user_id) VALUES(1,'usr_A'),(2,'usr_B')",
    );
    execute(
        &db,
        "INSERT INTO assistant_session(id,owner_id) VALUES ('session-a',1),('session-b',2)",
    );
    execute(&db, "INSERT INTO assistant_message(id,session_id,content) VALUES ('m1','session-a','draft-A'),('m2','session-b','draft-B')");
    execute(
        &db,
        "INSERT INTO memos VALUES ('usr_a','stamp','memo-content')",
    );
    execute(
        &db,
        "INSERT INTO cache_world(id, name) VALUES ('world-id','world-cache')",
    );
    let snapshot = scan(&db).unwrap();
    let counts = snapshot.account_preview().unwrap();
    assert_eq!(
        counts
            .iter()
            .map(|group| group.selected(DatasetUploads::default()))
            .sum::<u32>(),
        1
    );
    for account in ["usr_A", "usr_B"] {
        let group = counts
            .iter()
            .find(|item| item.account.as_deref() == Some(account))
            .unwrap();
        assert_eq!(
            (
                group.sessions,
                group.messages,
                group.selected(DatasetUploads::ALL)
            ),
            (1, 1, 2)
        );
    }
    let memo = snapshot
        .rows
        .iter()
        .find(|item| item.key.table == "memos")
        .unwrap()
        .clone();
    let found = lookup_conflicts(&db, std::slice::from_ref(&memo)).unwrap();
    assert_eq!(found[&memo.key], memo.row.unwrap());
    let copy = temp.0.join("preview-backup.sqlite3");
    db.vacuum_into(&copy).unwrap();
    sanitize_backup_snapshot(
        &copy,
        DatasetUploads {
            memos: false,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(database_contains(&copy, b"world-cache"));
    for marker in [b"draft-A".as_slice(), b"draft-B", b"memo-content"] {
        assert!(!database_contains(&copy, marker));
    }
    assert_eq!(scan(&db).unwrap(), snapshot);
}

#[test]
fn backfilled_locations_invalidate_self_activity_cursors_and_cached_buckets() {
    let temp = TempProfile::new();
    let a = temp.db("a.sqlite3");
    let b = temp.db("b.sqlite3");
    ensure_required_database_schema(&a).unwrap();
    crate::database::schema::ensure_user_store_tables(&b, "usrowner").unwrap();
    crate::database::schema::ensure_user_store_tables(&b, "usrother").unwrap();
    execute(
        &b,
        "INSERT INTO usrother_activity_sync_state_v2(user_id,is_self) VALUES ('usr_other',1)",
    );
    execute(&a, "INSERT INTO owners(id, user_id) VALUES (1,'usr_owner')");
    execute(&a,"INSERT INTO gamelog_location(owner_id,created_at,location) VALUES (1,'2026-12-09T01:00:00Z','wrld_a:1')");
    execute(&b,"INSERT INTO usrowner_activity_sync_state_v2(user_id,is_self,source_last_created_at) VALUES ('usr_owner',1,'2026-12-11T01:00:00Z'),('usr_friend',0,'2026-12-10T01:00:00Z')");
    execute(&b,"INSERT INTO usrowner_activity_bucket_cache_v2(user_id,range_days,view_kind) VALUES ('usr_owner',30,'self')");
    let updates = rows(&a, "gamelog_location");
    assert_eq!(
        apply(&b, &new_rows(&updates), &updates).unwrap(),
        ApplyReport::Applied { changed: 1 }
    );
    assert_eq!(
        read_row(&b, "SELECT user_id FROM usrowner_activity_sync_state_v2"),
        vec![vec![serde_json::json!("usr_friend")]]
    );
    assert!(read_row(&b, "SELECT * FROM usrowner_activity_bucket_cache_v2").is_empty());
    assert_eq!(
        read_row(&b, "SELECT user_id FROM usrother_activity_sync_state_v2").len(),
        1
    );
    execute(&a, "INSERT INTO gamelog_location(created_at,location) VALUES ('2026-12-07T01:00:00Z','wrld_b:1')");
    let shared: Vec<_> = rows(&a, "gamelog_location")
        .into_iter()
        .filter(|row| !updates.contains(row))
        .collect();
    assert_eq!(
        apply(&b, &new_rows(&shared), &shared).unwrap(),
        ApplyReport::Applied { changed: 1 }
    );
    assert!(read_row(&b, "SELECT user_id FROM usrother_activity_sync_state_v2").is_empty());
}
