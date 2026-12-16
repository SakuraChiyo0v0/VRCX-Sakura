use serde_json::json;
use vrcx_0_contracts::profile_history::ProfileHistoryField;

use super::*;

struct TempProfile(std::path::PathBuf);

impl TempProfile {
    fn new() -> Self {
        let path =
            std::env::temp_dir().join(format!("vrcx-profile-history-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn db(&self) -> DatabaseService {
        DatabaseService::new(&self.0.join("profile.sqlite3")).unwrap()
    }
}

impl Drop for TempProfile {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn query(owner: &OwnerId, cursor: Option<ProfileHistoryCursor>) -> ProfileHistoryQuery {
    ProfileHistoryQuery {
        expected_owner_user_id: owner.as_str().into(),
        target_user_id: "usr_friend".into(),
        fields: vec![ProfileHistoryField::Bio, ProfileHistoryField::BioLinks],
        cursor,
    }
}

fn record(db: &DatabaseService, owner: &OwnerId, second: u8, value: Value) {
    observe_profile_fields(
        db,
        owner,
        &ProfileFieldObservation {
            user_id: "usr_friend".into(),
            observed_at: format!("2026-12-11T09:17:{second:02}.000Z"),
            fields: vec![(ProfileHistoryField::BioLinks, value)],
        },
    )
    .unwrap();
}

#[test]
fn managed_history_tracks_comparisons_but_keeps_self_and_represented_group_history(
) -> crate::Result<()> {
    let root = TempProfile::new();
    let db = root.db();
    let owner = OwnerId::new("usr_owner");
    crate::collection_mode::set_managed(&db, owner.as_str(), true)?;
    for (time, value) in [("01", "a"), ("02", "b")] {
        for user in [owner.as_str(), "usr_friend"] {
            observe_profile_fields(
                &db,
                &owner,
                &ProfileFieldObservation {
                    user_id: user.into(),
                    observed_at: format!("2026-12-12T11:12:{time}.000Z"),
                    fields: vec![
                        (ProfileHistoryField::BioLinks, json!([value])),
                        (ProfileHistoryField::RepresentedGroup, json!(value)),
                    ],
                },
            )?;
        }
    }
    let read = |user: &str| {
        query_profile_history(
            &db,
            &owner,
            ProfileHistoryQuery {
                target_user_id: user.to_owned(),
                fields: vec![
                    ProfileHistoryField::BioLinks,
                    ProfileHistoryField::RepresentedGroup,
                ],
                ..query(&owner, None)
            },
        )
    };
    assert_eq!(read(owner.as_str())?.entries.len(), 2);
    let friend = read("usr_friend")?;
    assert_eq!(friend.entries.len(), 1);
    assert_eq!(
        friend.entries[0].field,
        ProfileHistoryField::RepresentedGroup
    );
    crate::collection_mode::set_managed(&db, owner.as_str(), false)?;
    db.execute_non_query(
        "UPDATE dataset_sync_collection_mode SET resumed_at='2026-12-12T11:12:02.500Z'",
        &Default::default(),
    )?;
    for (time, value, count) in [("03", "c", 1), ("04", "d", 2)] {
        observe_profile_fields(
            &db,
            &owner,
            &ProfileFieldObservation {
                user_id: "usr_friend".into(),
                observed_at: format!("2026-12-12T11:12:{time}.000Z"),
                fields: vec![(ProfileHistoryField::BioLinks, json!([value]))],
            },
        )?;
        assert_eq!(read("usr_friend")?.entries.len(), count);
    }
    Ok(())
}

#[test]
fn baseline_repeated_and_late_observations_do_not_create_changes() {
    let root = TempProfile::new();
    let db = root.db();
    let owner = OwnerId::new("usr_owner");
    record(&db, &owner, 0, json!(["https://example.test/a"]));
    record(&db, &owner, 3, json!(["https://example.test/a"]));
    record(&db, &owner, 2, json!(["https://example.test/b"]));
    assert!(query_profile_history(&db, &owner, query(&owner, None))
        .unwrap()
        .entries
        .is_empty());
    record(&db, &owner, 5, json!([]));
    record(&db, &owner, 6, json!(["https://example.test/a"]));
    let page = query_profile_history(&db, &owner, query(&owner, None)).unwrap();
    assert_eq!(page.entries.len(), 2);
    assert_eq!(page.entries[0].before.as_deref(), Some("[]"));
    assert_eq!(page.entries[1].after, "[]");
    assert_eq!(
        page.entries[1].prior_observed_at.as_deref(),
        Some("2026-12-11T09:17:03.000Z")
    );
    let other = OwnerId::new("usr_other");
    assert!(query_profile_history(&db, &other, query(&owner, None)).is_err());
    assert!(query_profile_history(&db, &other, query(&other, None))
        .unwrap()
        .entries
        .is_empty());
}

#[test]
fn backup_includes_history_only_when_uploads_are_allowed() {
    let root = TempProfile::new();
    let db = root.db();
    let owner = OwnerId::new("usr_owner");
    record(&db, &owner, 0, json!([]));
    record(&db, &owner, 1, json!(["https://example.test/a"]));
    crate::collection_mode::set_managed(&db, owner.as_str(), true).unwrap();
    assert!(crate::dataset::scan(&db)
        .unwrap()
        .rows
        .iter()
        .all(|row| row.key.table != "dataset_sync_collection_mode"));
    for allow in [false, true] {
        let snapshot = root.0.join(format!("backup-{allow}.sqlite3"));
        db.vacuum_into(&snapshot).unwrap();
        crate::dataset::sanitize_backup_snapshot(
            &snapshot,
            crate::dataset::DatasetUploads {
                profile_history: allow,
                ..Default::default()
            },
        )
        .unwrap();
        let data = crate::dataset::scan_path(&snapshot).unwrap();
        assert_eq!(
            data.rows
                .iter()
                .filter(|row| row.key.table.ends_with(HISTORY_SUFFIX))
                .count(),
            usize::from(allow)
        );
        assert!(data
            .excluded_tables
            .iter()
            .all(|table| !table.table.ends_with(STATE_SUFFIX)
                && table.table != "dataset_sync_collection_mode"));
    }
}

#[test]
fn pagination_keeps_events_at_the_same_timestamp_from_multiple_sources() {
    let root = TempProfile::new();
    let db = root.db();
    let owner = OwnerId::new("usr_owner");
    ensure_realtime_tables(&db, "usrowner").unwrap();
    record(&db, &owner, 0, json!([]));
    record(&db, &owner, 5, json!(["https://example.test/a"]));
    for _ in 0..PAGE_SIZE {
        db.execute_non_query(
            "INSERT INTO usrowner_feed_bio (created_at, user_id, previous_bio, bio)
             VALUES ('2026-12-11T09:17:05.000Z', 'usr_friend', 'before', 'after')",
            &Default::default(),
        )
        .unwrap();
    }
    let first = query_profile_history(&db, &owner, query(&owner, None)).unwrap();
    assert_eq!(first.entries.len(), PAGE_SIZE);
    assert_eq!(first.entries[0].field, ProfileHistoryField::BioLinks);
    let next = query_profile_history(&db, &owner, query(&owner, first.next_cursor)).unwrap();
    assert_eq!(next.entries.len(), 1);
    assert_eq!(next.entries[0].field, ProfileHistoryField::Bio);
    assert!(next.next_cursor.is_none());
}

#[test]
fn selected_categories_are_filtered_before_paging() {
    let root = TempProfile::new();
    let db = root.db();
    let owner = OwnerId::new("usr_owner");
    ensure_realtime_tables(&db, "usrowner").unwrap();
    record(&db, &owner, 0, json!([]));
    record(&db, &owner, 1, json!(["https://example.test/a"]));
    db.execute_non_query(
        "INSERT INTO usrowner_friend_log_history (created_at, user_id, type, previous_display_name, display_name)
         VALUES ('2026-12-11T09:17:02.000Z', 'usr_friend', 'DisplayName', 'Old name', 'New name')",
        &Default::default(),
    ).unwrap();
    for _ in 0..=PAGE_SIZE {
        db.execute_non_query(
            "INSERT INTO usrowner_feed_bio (created_at, user_id, previous_bio, bio)
             VALUES ('2026-12-11T09:18:00.000Z', 'usr_friend', 'before', 'after')",
            &Default::default(),
        )
        .unwrap();
    }
    let mut selected = query(&owner, None);
    selected.fields = vec![
        ProfileHistoryField::BioLinks,
        ProfileHistoryField::DisplayName,
    ];
    let page = query_profile_history(&db, &owner, selected).unwrap();
    assert_eq!(
        page.entries
            .into_iter()
            .map(|entry| entry.field)
            .collect::<Vec<_>>(),
        [
            ProfileHistoryField::DisplayName,
            ProfileHistoryField::BioLinks
        ]
    );
    assert!(page.next_cursor.is_none());

    let mut empty = query(&owner, None);
    empty.fields.clear();
    let empty_page = query_profile_history(&db, &owner, empty).unwrap();
    assert!(empty_page.entries.is_empty());
    assert!(empty_page.next_cursor.is_none());
}

#[test]
fn friend_signature_pages_skip_status_only_changes_and_preserve_clears() -> crate::Result<()> {
    let root = TempProfile::new();
    let db = root.db();
    let owner = OwnerId::new("usr_owner");
    ensure_realtime_tables(&db, "usrowner")?;
    db.execute_non_query(
        "INSERT INTO usrowner_feed_status
        (created_at, user_id, previous_status, status, previous_status_description, status_description)
        VALUES
        ('2026-12-11T09:17:00Z', 'usr_friend', 'active', 'active', 'old', ''),
        ('2026-12-11T09:18:00Z', 'usr_friend', 'active', 'busy', '', 'new'),
        ('2026-12-11T09:19:00Z', 'usr_other', 'active', 'busy', 'other', 'unrelated')",
        &Default::default(),
    )?;
    for _ in 0..=PAGE_SIZE {
        db.execute_non_query(
            "INSERT INTO usrowner_feed_status
            (created_at, user_id, previous_status, status, previous_status_description, status_description)
            VALUES ('2026-12-11T09:20:00Z', 'usr_friend', 'busy', 'active', 'new', 'new')",
            &Default::default(),
        )?;
    }
    let page = query_profile_history(
        &db,
        &owner,
        ProfileHistoryQuery {
            fields: vec![ProfileHistoryField::StatusDescription],
            ..query(&owner, None)
        },
    )?;
    assert!(page.next_cursor.is_none());
    assert_eq!(page.entries.len(), 2);
    assert!(page
        .entries
        .iter()
        .all(|entry| entry.field == ProfileHistoryField::StatusDescription));
    assert_eq!(page.entries[0].before.as_deref(), Some(r#""""#));
    assert_eq!(page.entries[0].after, r#""new""#);
    assert_eq!(page.entries[1].before.as_deref(), Some(r#""old""#));
    assert_eq!(page.entries[1].after, r#""""#);
    Ok(())
}

#[test]
fn own_profile_history_separates_bio_and_signature_from_status() -> crate::Result<()> {
    let root = TempProfile::new();
    let db = root.db();
    let owner = OwnerId::new("usr_owner");
    ensure_realtime_tables(&db, "usrowner")?;
    db.execute_non_query(
        "INSERT INTO usrowner_self_profile_log (created_at, field, previous_value, value)
         VALUES ('2026-12-11T09:17:00Z', 'bio', 'old bio', 'new bio'),
                ('2026-12-11T09:18:00Z', 'statusDescription', '', 'first message'),
                ('2026-12-11T09:19:00Z', 'status', 'busy', 'active')",
        &Default::default(),
    )?;
    let read = |field| {
        query_profile_history(
            &db,
            &owner,
            ProfileHistoryQuery {
                target_user_id: owner.as_str().into(),
                fields: vec![field],
                ..query(&owner, None)
            },
        )
    };
    let bio = read(ProfileHistoryField::Bio)?;
    assert_eq!(bio.entries.len(), 1);
    assert_eq!(bio.entries[0].after, r#""new bio""#);
    let signature = read(ProfileHistoryField::StatusDescription)?;
    assert_eq!(signature.entries.len(), 1);
    assert!(signature.entries[0].before.is_none());
    assert_eq!(signature.entries[0].after, r#""first message""#);
    Ok(())
}

#[test]
fn legacy_link_changes_are_not_misclassified_or_doubled() {
    let dir = TempProfile::new();
    let db = dir.db();
    let owner = OwnerId::new("usr_owner");
    db.execute_non_query(
        "CREATE TABLE usrowner_feed_bio (id INTEGER PRIMARY KEY, created_at TEXT, user_id TEXT,display_name TEXT, bio TEXT, previous_bio TEXT, bio_links TEXT, previous_bio_links TEXT)",
        &Default::default()).unwrap();
    db.execute_non_query(
        "INSERT INTO usrowner_feed_bio(created_at,user_id,bio,previous_bio,bio_links,previous_bio_links) VALUES
        ('2026-12-11T09:17:05.000Z','usr_friend','abc','abc','[\"new\"]','[]'),
        ('2026-12-11T09:17:09.000Z','usr_friend','abc','abc','invalid','[]')",&Default::default()).unwrap();
    let read = || {
        query_profile_history(&db, &owner, query(&owner, None))
            .unwrap()
            .entries
    };
    let initial = read();
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].field, ProfileHistoryField::BioLinks);
    assert_eq!(initial[0].after, r#"["new"]"#);
    record(&db, &owner, 1, json!([]));
    record(&db, &owner, 5, json!(["new"]));
    let current = read();
    assert_eq!(current.len(), 1);
    assert!(current[0].prior_observed_at.is_some());
}
