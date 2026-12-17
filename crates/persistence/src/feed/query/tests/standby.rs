use super::*;
use crate::dataset::{self, standby};
use serde_json::json;
use vrcx_0_sync_protocol::dataset::collection::StandbyScope;

fn activate(db: &DatabaseService) -> crate::Result<StandbyScope> {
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

fn record(db: &DatabaseService, entries: Vec<FeedLiveEntry>) -> crate::Result<()> {
    write_realtime_batch(
        db,
        &OwnerId::new("usr_self"),
        &RealtimePersistenceBatch {
            feed_entries: entries,
            ..Default::default()
        },
    )?;
    Ok(())
}

fn query() -> FeedRowsQueryInput {
    serde_json::from_value(json!({"userId":"usr_self","mode":"lookup","maxEntries":80})).unwrap()
}

#[test]
fn managed_feed_reopens_filters_and_pages_across_overlapping_row_numbers() -> crate::Result<()> {
    let dir = TestDir::new("standby-feed-pages");
    let path = dir.path.join("profile.sqlite3");
    let db = DatabaseService::new(&path)?;
    let stamp = "2026-12-11T12:00:00.000Z";
    record(&db, vec![gps_entry(stamp, "usr_old", "Old", "wrld_old:1")])?;
    let scope = activate(&db)?;
    record(
        &db,
        vec![
            gps_world_entry(stamp, "usr_friend", "Alice", "wrld_home:1", "House_100%"),
            status_entry(stamp, "usr_friend", "Alice", "busy"),
            gps_entry("2026-12-11T12:01:00.000Z", "usr_next", "Next", "private"),
        ],
    )?;
    assert_eq!(feed_rows_query(&db, query())?.len(), 4);
    standby::interrupt(&db, "one", &scope.profile_id, None)?;
    drop(db);
    let db = DatabaseService::new(&path)?;
    let latest = feed_latest_query(
        &db,
        serde_json::from_value(json!({"userId":"usr_self","maxRows":4}))?,
        vec![],
        0,
        true,
    )?;
    assert!(latest.managed);
    assert_eq!(
        latest
            .rows
            .iter()
            .map(|r| r.display_name.as_deref().unwrap())
            .collect::<Vec<_>>(),
        ["Next", "Old", "Alice", "Alice"]
    );
    let mut page = query();
    page.max_entries = 1;
    for expected in &latest.rows {
        let got = feed_rows_query(&db, page.clone())?;
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].user_id, expected.user_id);
        assert_eq!(got[0].source_rank, expected.source_rank);
        page.cursor = super::super::feed_cursor_from_row(&got[0]);
    }
    assert!(feed_rows_query(&db, page)?.is_empty());
    let mut filter = query();
    filter.vip_list = vec!["usr_friend".into()];
    filter.location_hidden_user_ids = filter.vip_list.clone();
    let rows = feed_rows_query(&db, filter.clone())?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status.as_deref(), Some("busy"));
    filter.excluded_user_ids = filter.vip_list.clone();
    assert!(feed_rows_query(&db, filter)?.is_empty());
    let mut lookup = query();
    lookup.scoped_user_ids = vec!["usr_friend".into()];
    lookup.mode = FeedQueryMode::Search;
    lookup.search = "House_100%".into();
    lookup.date_from = stamp.into();
    lookup.date_to = stamp.into();
    let rows = feed_rows_query_interruptible(&db, lookup.clone(), || false)?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].location.as_deref(), Some("wrld_home:1"));
    lookup.date_from = "2026-12-11T12:00:01.000Z".into();
    assert!(feed_rows_query(&db, lookup)?.is_empty());
    let other = FeedRowsQueryInput {
        user_id: "usr_other".into(),
        ..query()
    };
    assert!(feed_rows_query(&db, other)?.is_empty());
    standby::activate(
        &db,
        &StandbyScope {
            generation: 2,
            ..scope
        },
        1200,
        None,
    )?;
    assert_eq!(feed_rows_query(&db, query())?.len(), 1);
    Ok(())
}

#[test]
fn managed_feed_prefers_canonical_metadata_without_hiding_returns() -> crate::Result<()> {
    let dir = TestDir::new("standby-feed-overlap");
    let db = DatabaseService::new(&dir.path.join("profile.sqlite3"))?;
    let event = |s, name, place| {
        gps_entry(
            &format!("2026-12-11T12:00:{s:02}.000Z"),
            "usr_friend",
            name,
            place,
        )
    };
    record(&db, vec![event(1, "Canonical", "a")])?;
    let scope = activate(&db)?;
    standby::interrupt(&db, "one", &scope.profile_id, None)?;
    record(
        &db,
        vec![
            event(0, "Local", "a"),
            event(2, "Local", "b"),
            event(4, "Local", "a"),
            event(14, "Local", "a"),
        ],
    )?;
    let rows = feed_rows_query(&db, query())?;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[3].display_name.as_deref(), Some("Canonical"));
    assert_eq!(rows[2].location.as_deref(), Some("b"));
    let searched = super::super::feed_search_query(
        &db,
        serde_json::from_value(json!({"userId":"usr_self","maxRows":100,"search":"Local"}))?,
        vec![],
        0,
        true,
    )?;
    assert_eq!(searched.rows.len(), 3);
    assert_eq!(standby::report(&db, &scope)?.pending, 4);
    Ok(())
}
