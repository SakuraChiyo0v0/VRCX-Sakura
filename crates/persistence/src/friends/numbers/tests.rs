use super::*;
use crate::friends::{
    friend_log_current_list, friend_log_initialize, FriendLogCurrentEntryInput,
    FriendLogReplaceOptionsInput,
};
use crate::realtime::ensure_realtime_tables;
use serde_json::json;
use std::path::PathBuf;

struct Fixture(PathBuf);
impl Fixture {
    fn create() -> Result<(Self, DatabaseService)> {
        let root =
            std::env::temp_dir().join(format!("sakura-number-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("VRCX"))?;
        let fixture = Self(root);
        let original = fixture.0.join("VRCX/VRCX.sqlite3");
        let conn = Connection::open(original).map_err(Error::sqlite)?;
        conn.execute_batch("CREATE TABLE usrself_friend_log_current(user_id TEXT PRIMARY KEY, friend_number INTEGER);
            INSERT INTO usrself_friend_log_current VALUES ('old',1),('again',2),('gone',4);
            CREATE TABLE usrself_friend_log_history(user_id TEXT,friend_number INTEGER,created_at TEXT,type TEXT);
            INSERT INTO usrself_friend_log_history VALUES ('gone_old',5,'2025-04-20T00:00:00Z','Unfriend');").map_err(Error::sqlite)?;
        let db = DatabaseService::new(&fixture.0.join("current.db"))?;
        crate::config::ensure_config_table(&db)?;
        ensure_realtime_tables(&db, "usrself")?;
        ensure_realtime_tables(&db, "usrother")?;
        db.execute_non_query("INSERT INTO usrself_friend_log_current VALUES
          ('old','New name','Trusted',3),('later','Later','Known',1),('new','New','User',2),('again','Again','User',4),('unknown','Unknown','Visitor',5)",&Default::default())?;
        db.execute_non_query(
            "INSERT INTO usrother_friend_log_current VALUES ('old','Same','User',9)",
            &Default::default(),
        )?;
        db.execute_non_query(
            "INSERT INTO usrself_friend_log_history(user_id,created_at,type,friend_number) VALUES
            ('again','2026-04-01T00:00:00Z','Unfriend',2),
            ('again','2026-04-15T00:00:00Z','Friend',4),
            ('new','2026-04-02T03:00:00+08:00','Friend',2),
            ('new','2026-04-14T03:00:00+08:00','Friend',2),
            ('later','2026-04-01T23:30:00Z','Friend',1),
            ('deleted','2026-04-03T01:10:00Z','Unfriend',7)",
            &Default::default(),
        )?;
        Ok((fixture, db))
    }
    fn plan(
        &self,
        db: &DatabaseService,
        source: FriendNumberSource,
        token: Option<&str>,
    ) -> Result<Option<FriendNumberPreview>> {
        recover(db, "usr_self", source, token, Some(&self.0))
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn numbers(db: &DatabaseService) -> Result<Vec<(String, i64)>> {
    Ok(friend_log_current_list(db, "usr_self".into())?
        .into_iter()
        .map(|r| (r.user_id, r.friend_number))
        .collect())
}

#[test]
fn matches_ids_reserves_holes_orders_by_time_and_supports_undo_after_restart() -> Result<()> {
    let (f, db) = Fixture::create()?;
    let before = numbers(&db)?;
    let file = f.0.join("VRCX/VRCX.sqlite3");
    let source = std::fs::read(&file)?;
    let log = db.execute(
        "SELECT * FROM usrself_friend_log_history ORDER BY id",
        &Default::default(),
    )?;
    let preview = f.plan(&db, FriendNumberSource::Vrcx, None)?.unwrap();
    assert_eq!(numbers(&db)?, before);
    assert!(f.plan(&db, FriendNumberSource::Backup, None)?.is_none());
    assert_eq!(
        preview
            .rows
            .iter()
            .map(|r| (r.user_id.as_str(), r.number))
            .collect::<Vec<_>>(),
        [
            ("old", 1),
            ("new", 6),
            ("later", 8),
            ("again", 9),
            ("unknown", 10)
        ]
    );
    assert_eq!(preview.rows[0].basis, FriendNumberBasis::Original);
    assert_eq!(preview.rows[1].basis, FriendNumberBasis::Added);
    assert_eq!(preview.rows[4].basis, FriendNumberBasis::Estimated);
    let restored = f
        .plan(&db, FriendNumberSource::Vrcx, Some(&preview.token))?
        .unwrap();
    drop(db);
    let db = DatabaseService::new(&f.0.join("current.db"))?;
    assert_eq!(
        numbers(&db)?,
        restored
            .rows
            .iter()
            .map(|r| (r.user_id.clone(), r.number))
            .collect::<Vec<_>>()
    );
    let first = &friend_log_current_list(&db, "usr_self".into())?[0];
    assert_eq!(first.display_name, "New name");
    assert_eq!(first.trust_level, "Trusted");
    assert_eq!(
        friend_log_current_list(&db, "usr_other".into())?[0].friend_number,
        9
    );
    assert_eq!(
        db.execute(
            "SELECT * FROM usrself_friend_log_history ORDER BY id",
            &Default::default()
        )?,
        log
    );
    assert_eq!(std::fs::read(file)?, source);
    assert!(f
        .plan(&db, FriendNumberSource::Vrcx, Some(&preview.token))
        .is_err());
    let unchanged = f.plan(&db, FriendNumberSource::Vrcx, None)?.unwrap();
    assert!(unchanged.rows.iter().all(|r| r.number == r.previous_number));
    assert!(f
        .plan(&db, FriendNumberSource::Vrcx, Some(&unchanged.token))
        .is_err());
    let undo = f.plan(&db, FriendNumberSource::Backup, None)?.unwrap();
    f.plan(&db, FriendNumberSource::Backup, Some(&undo.token))?
        .unwrap();
    assert_eq!(numbers(&db)?, before);
    Ok(())
}

#[test]
fn simultaneous_additions_keep_the_order_in_the_original_event_numbers() -> Result<()> {
    let (f, db) = Fixture::create()?;
    db.execute_non_query("UPDATE usrself_friend_log_history SET created_at='2026-04-02T03:00:00+08:00',friend_number=3 WHERE user_id='later'",&Default::default())?;
    let preview = f.plan(&db, FriendNumberSource::Vrcx, None)?.unwrap();
    assert_eq!(preview.rows[1].user_id, "new");
    assert_eq!(preview.rows[2].user_id, "later");
    assert!(preview.rows[1].previous_number > preview.rows[2].previous_number);
    Ok(())
}

#[test]
fn rejects_an_unsafe_source_number_and_handles_exhausted_sequences() -> Result<()> {
    let (f, db) = Fixture::create()?;
    let conn = Connection::open(f.0.join("VRCX/VRCX.sqlite3")).map_err(Error::sqlite)?;
    conn.execute(
        "UPDATE usrself_friend_log_current SET friend_number=? WHERE user_id='gone'",
        [i64::MAX],
    )
    .map_err(Error::sqlite)?;
    assert!(f.plan(&db, FriendNumberSource::Vrcx, None)?.is_none());
    db.execute_non_query("UPDATE usrself_friend_log_history SET friend_number=9223372036854775807 WHERE user_id='later'",&Default::default())?;
    assert!(db
        .write_transaction(|tx| super::super::next_friend_number(tx, "usrself"))
        .is_err());
    Ok(())
}

#[test]
fn matching_readdition_in_both_logs_keeps_the_number_from_the_source() -> Result<()> {
    let (f, db) = Fixture::create()?;
    let conn = Connection::open(f.0.join("VRCX/VRCX.sqlite3")).map_err(Error::sqlite)?;
    conn.execute_batch(
        "INSERT INTO usrself_friend_log_history VALUES
        ('again',2,'2026-03-31T23:59:00Z','Unfriend'),
        ('again',2,'2026-04-15T00:00:00Z','Friend');",
    )
    .map_err(Error::sqlite)?;
    let preview = f.plan(&db, FriendNumberSource::Vrcx, None)?.unwrap();
    let row = preview.rows.iter().find(|r| r.user_id == "again").unwrap();
    assert_eq!((row.number, row.basis), (2, FriendNumberBasis::Original));
    Ok(())
}

#[test]
fn realtime_profile_changes_cannot_revert_restored_numbers() -> Result<()> {
    let (f, db) = Fixture::create()?;
    let preview = f.plan(&db, FriendNumberSource::Vrcx, None)?.unwrap();
    f.plan(&db, FriendNumberSource::Vrcx, Some(&preview.token))?
        .unwrap();
    db.write_transaction(|tx| {
        super::super::upsert_friend_log_current(
            tx,
            "usrself",
            &vrcx_0_contracts::realtime::FriendLogUpsert {
                target_user_id: "old".into(),
                display_name: "Updated".into(),
                trust_level: "Trusted".into(),
                friend_number: 3,
                created_at: "2026-06-02T00:00:00Z".into(),
                force_history: false,
            },
            true,
            false,
        )
    })?;
    let first = &friend_log_current_list(&db, "usr_self".into())?[0];
    assert_eq!(first.friend_number, 1);
    assert_eq!(first.display_name, "Updated");
    let sync = crate::dataset::scan(&db)?;
    assert!(sync
        .rows
        .iter()
        .any(|r| r.key.table == "usrself_friend_log_current"));
    assert!(!sync.rows.iter().any(|r| r.key.table == "configs"));
    Ok(())
}

#[test]
fn rejects_wrong_account_duplicate_source_and_changed_rows() -> Result<()> {
    let (f, db) = Fixture::create()?;
    assert!(recover(&db, "usr_other", FriendNumberSource::Vrcx, None, Some(&f.0))?.is_none());
    assert!(f.plan(&db, FriendNumberSource::Vrcx0, None)?.is_none());
    let preview = f.plan(&db, FriendNumberSource::Vrcx, None)?.unwrap();
    db.execute_non_query(
        "UPDATE usrself_friend_log_current SET friend_number=22 WHERE user_id='new'",
        &Default::default(),
    )?;
    let before = numbers(&db)?;
    assert!(f
        .plan(&db, FriendNumberSource::Vrcx, Some(&preview.token))
        .is_err());
    assert_eq!(numbers(&db)?, before);
    let conn = Connection::open(f.0.join("VRCX/VRCX.sqlite3")).map_err(Error::sqlite)?;
    conn.execute(
        "UPDATE usrself_friend_log_current SET friend_number=1 WHERE user_id='gone'",
        [],
    )
    .map_err(Error::sqlite)?;
    assert!(f.plan(&db, FriendNumberSource::Vrcx, None)?.is_none());
    assert!(f.plan(&db, FriendNumberSource::Backup, None)?.is_none());
    Ok(())
}

#[test]
fn failed_write_rolls_back_both_numbers_and_backup() -> Result<()> {
    let (f, db) = Fixture::create()?;
    let preview = f.plan(&db, FriendNumberSource::Vrcx, None)?.unwrap();
    let before = numbers(&db)?;
    db.execute_non_query("CREATE TRIGGER reject_change BEFORE UPDATE ON usrself_friend_log_current WHEN OLD.user_id='new' BEGIN SELECT RAISE(ABORT,'interrupted'); END",&Default::default())?;
    assert!(f
        .plan(&db, FriendNumberSource::Vrcx, Some(&preview.token))
        .is_err());
    assert_eq!(numbers(&db)?, before);
    assert!(f.plan(&db, FriendNumberSource::Backup, None)?.is_none());
    Ok(())
}

#[test]
fn changed_membership_blocks_undo_and_concurrent_initialization_is_safe() -> Result<()> {
    let (f, db) = Fixture::create()?;
    let preview = f.plan(&db, FriendNumberSource::Vrcx, None)?.unwrap();
    f.plan(&db, FriendNumberSource::Vrcx, Some(&preview.token))?
        .unwrap();
    let before = numbers(&db)?;
    assert!(friend_log_initialize(
        &db,
        "usr_self".into(),
        vec![FriendLogCurrentEntryInput {
            user_id: "from_api".into(),
            display_name: "Other".into(),
            trust_level: None,
            friend_number: json!(1),
        }],
        FriendLogReplaceOptionsInput::default()
    )
    .is_err());
    assert_eq!(numbers(&db)?, before);
    db.execute_non_query(
        "DELETE FROM usrself_friend_log_current WHERE user_id='again'",
        &Default::default(),
    )?;
    assert!(f.plan(&db, FriendNumberSource::Backup, None)?.is_none());
    Ok(())
}

#[test]
fn snapshot_survives_renumbering_and_undo_and_cannot_be_overwritten() -> Result<()> {
    let (f, db) = Fixture::create()?;
    let source = FriendNumberSource::Snapshot;
    let expected = numbers(&db)?;
    assert!(f.plan(&db, source, None)?.is_none());
    assert!(save_friend_numbers(&db, "usr_self")?);
    db.execute_non_query(
        "UPDATE usrself_friend_log_current SET friend_number=6-friend_number",
        &Default::default(),
    )?;
    let shuffled = numbers(&db)?;
    assert!(save_friend_numbers(&db, "usr_self").is_err());
    assert!(f.plan(&db, FriendNumberSource::Backup, None)?.is_none());
    let plan = f.plan(&db, source, None)?.unwrap();
    assert_eq!(plan.rows[0].user_id, "later");
    f.plan(&db, source, Some(&plan.token))?;
    assert_eq!(numbers(&db)?, expected);
    let undo = f.plan(&db, FriendNumberSource::Backup, None)?.unwrap();
    f.plan(&db, FriendNumberSource::Backup, Some(&undo.token))?;
    assert_eq!(numbers(&db)?, shuffled);
    assert_eq!(f.plan(&db, source, None)?.unwrap().token, plan.token);
    Ok(())
}
