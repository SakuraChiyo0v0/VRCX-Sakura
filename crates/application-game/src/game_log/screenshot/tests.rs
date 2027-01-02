use vrcx_0_contracts::game_log::{GameLogJoinLeaveEntry, GameLogLocationEntry, GameLogWriteBatch};

use crate::game_log::runtime_state::{PlayerState, RuntimeSnapshot};
use crate::ports::TestGameStateStore;
use crate::GameLogWriter;

use super::*;

fn test_store(_name: &str) -> TestGameStateStore {
    TestGameStateStore::default()
}

const LOCATION: &str = "wrld_live:123";
const LOCATION_AT: &str = "2026-04-30T10:00:00.000Z";
const SHOT_AT: &str = "2026-04-30T10:15:00.000Z";

fn join_leave_entry(
    created_at: &str,
    event_type: &str,
    display_name: &str,
    user_id: &str,
) -> GameLogJoinLeaveEntry {
    GameLogJoinLeaveEntry {
        created_at: created_at.to_string(),
        event_type: event_type.to_string(),
        display_name: display_name.to_string(),
        location: LOCATION.to_string(),
        user_id: user_id.to_string(),
        world_name: "Live World".to_string(),
        time: 0,
    }
}

fn write_visited_location(
    store: &TestGameStateStore,
    time: i64,
    join_leave: Vec<GameLogJoinLeaveEntry>,
) {
    let batch = GameLogWriteBatch {
        locations: vec![GameLogLocationEntry {
            created_at: LOCATION_AT.to_string(),
            location: LOCATION.to_string(),
            world_id: "wrld_live".to_string(),
            world_name: "Live World".to_string(),
            time,
            group_name: String::new(),
        }],
        join_leave,
        ..Default::default()
    };
    store.write_game_log(&OwnerId::new(""), &batch).unwrap();
}

fn context_at(store: &TestGameStateStore, created_at: &str) -> Option<ScreenshotContext> {
    let input = ScreenshotInput {
        game_user_id: Some("usr_self".into()),
        created_at: created_at.to_string(),
        path: "screenshot.png".to_string(),
        snapshot: RuntimeSnapshot::default(),
    };
    screenshot_context(store, &OwnerId::new(""), &input).unwrap()
}

#[test]
fn snapshot_location_short_circuits_the_database_lookup() {
    let store = test_store("screenshot-snapshot-shortcircuit");
    let input = ScreenshotInput {
        game_user_id: Some("usr_self".into()),
        created_at: SHOT_AT.to_string(),
        path: "screenshot.png".to_string(),
        snapshot: RuntimeSnapshot {
            ready: true,
            has_player_events: true,
            location: LOCATION.to_string(),
            world_name: "Live World".to_string(),
            destination: String::new(),
            started_at: String::new(),
            players: vec![PlayerState {
                user_id: "usr_a".to_string(),
                display_name: "Alice".to_string(),
                join_time_ms: None,
            }],
        },
    };

    let context = screenshot_context(&store, &OwnerId::new(""), &input)
        .unwrap()
        .unwrap();
    assert_eq!(context.location, LOCATION);
    assert_eq!(context.world_name, "Live World");
    assert_eq!(context.players.len(), 1);
    assert_eq!(context.players[0].user_id, "usr_a");
}

#[test]
fn no_location_history_returns_none() {
    let store = test_store("screenshot-no-history");

    assert!(context_at(&store, SHOT_AT).is_none());
}

#[test]
fn location_exactly_at_max_age_boundary_is_still_used() {
    let store = test_store("screenshot-boundary-included");
    write_visited_location(&store, 0, vec![]);

    let context = context_at(&store, SHOT_AT).unwrap();

    assert_eq!(context.location, LOCATION);
    assert!(context.players.is_empty());
}

#[test]
fn location_one_ms_past_max_age_boundary_is_rejected() {
    let store = test_store("screenshot-boundary-excluded");
    write_visited_location(&store, 0, vec![]);

    assert!(context_at(&store, "2026-04-30T10:15:00.001Z").is_none());
}

#[test]
fn join_events_dedupe_by_user_id_key() {
    let store = test_store("screenshot-join-dedupe-id");
    write_visited_location(
        &store,
        0,
        vec![
            join_leave_entry(
                "2026-04-30T10:01:00.000Z",
                "OnPlayerJoined",
                "Alice",
                "usr_a",
            ),
            join_leave_entry(
                "2026-04-30T10:02:00.000Z",
                "OnPlayerJoined",
                "Alice",
                "usr_a",
            ),
        ],
    );

    let context = context_at(&store, SHOT_AT).unwrap();

    assert_eq!(context.players.len(), 1);
    assert_eq!(context.players[0].user_id, "usr_a");
}

#[test]
fn join_events_dedupe_by_display_name_when_user_id_missing() {
    let store = test_store("screenshot-join-dedupe-name");
    write_visited_location(
        &store,
        0,
        vec![
            join_leave_entry("2026-04-30T10:01:00.000Z", "OnPlayerJoined", "NoId", ""),
            join_leave_entry("2026-04-30T10:02:00.000Z", "OnPlayerJoined", "NoId", ""),
        ],
    );

    let context = context_at(&store, SHOT_AT).unwrap();

    assert_eq!(context.players.len(), 1);
    assert_eq!(context.players[0].display_name, "NoId");
}

#[test]
fn distinct_user_ids_with_the_same_display_name_are_not_merged() {
    let store = test_store("screenshot-join-distinct-ids");
    write_visited_location(
        &store,
        0,
        vec![
            join_leave_entry(
                "2026-04-30T10:01:00.000Z",
                "OnPlayerJoined",
                "Twin",
                "usr_a",
            ),
            join_leave_entry(
                "2026-04-30T10:02:00.000Z",
                "OnPlayerJoined",
                "Twin",
                "usr_b",
            ),
        ],
    );

    let context = context_at(&store, SHOT_AT).unwrap();

    assert_eq!(context.players.len(), 2);
}

#[test]
fn leave_removes_player_by_user_id_key() {
    let store = test_store("screenshot-leave-by-id");
    write_visited_location(
        &store,
        0,
        vec![
            join_leave_entry(
                "2026-04-30T10:01:00.000Z",
                "OnPlayerJoined",
                "Alice",
                "usr_a",
            ),
            join_leave_entry("2026-04-30T10:02:00.000Z", "OnPlayerLeft", "Alice", "usr_a"),
        ],
    );

    let context = context_at(&store, SHOT_AT).unwrap();

    assert!(context.players.is_empty());
}

#[test]
fn leave_removes_anonymous_player_by_display_name_key() {
    let store = test_store("screenshot-leave-by-name");
    write_visited_location(
        &store,
        0,
        vec![
            join_leave_entry("2026-04-30T10:01:00.000Z", "OnPlayerJoined", "Bob", ""),
            join_leave_entry("2026-04-30T10:02:00.000Z", "OnPlayerLeft", "Bob", ""),
        ],
    );

    let context = context_at(&store, SHOT_AT).unwrap();

    assert!(context.players.is_empty());
}

#[test]
fn captured_author_does_not_follow_a_later_account_switch() {
    let scope = crate::RuntimeAuthScope::new();
    scope.set_identity("usr_first", "First User", "");
    let author = scope.identity();
    scope.set_identity("usr_second", "Second User", "");

    let metadata = build_metadata(&author, &ScreenshotContext::default(), "wrld_example", None);

    assert_eq!(metadata["author"]["id"], "usr_first");
    assert_eq!(metadata["author"]["displayName"], "First User");
    assert!(metadata["author"].get("avatarId").is_none());
}

const WINE_SCREENSHOT_PATH: &str = r"C:\users\steamuser\Pictures\VRChat\VRChat_2026-04-30.png";
const HOST_SCREENSHOT_PATH: &str =
    "/pfx/drive_c/users/steamuser/Pictures/VRChat/VRChat_2026-04-30.png";

#[derive(Default)]
struct WinePathHostActions {
    metadata_paths: std::sync::Mutex<Vec<String>>,
    metadata: std::sync::Mutex<Vec<serde_json::Value>>,
    indexed_paths: std::sync::Mutex<Vec<String>>,
    clipboard_paths: std::sync::Mutex<Vec<String>>,
    operations: std::sync::Mutex<Vec<&'static str>>,
}

impl GameLogHostActions for WinePathHostActions {
    fn quit_game(&self) -> i64 {
        0
    }

    fn copy_image_to_clipboard(&self, path: &str) -> Result<()> {
        self.operations.lock().unwrap().push("copy");
        self.clipboard_paths.lock().unwrap().push(path.to_string());
        Ok(())
    }

    fn ugc_photo_location(&self, configured_path: Option<String>) -> String {
        configured_path.unwrap_or_default()
    }

    fn add_screenshot_metadata(
        &self,
        path: &str,
        metadata: &str,
        _world_id: &str,
        _modify_filename: bool,
    ) -> String {
        self.metadata_paths.lock().unwrap().push(path.to_string());
        self.metadata
            .lock()
            .unwrap()
            .push(serde_json::from_str(metadata).unwrap());
        path.to_string()
    }

    fn index_new_screenshot(&self, path: &str) -> Result<()> {
        self.operations.lock().unwrap().push("index");
        self.indexed_paths.lock().unwrap().push(path.to_string());
        Ok(())
    }

    fn screenshot_avatar_id(&self, user_id: &str, captured_at_ms: i64) -> Option<String> {
        assert_eq!(user_id, "usr_self");
        assert_eq!(Some(captured_at_ms), parse_event_time_ms(SHOT_AT));
        Some("avtr_12345678-1234-1234-1234-1234567890ab".to_string())
    }

    fn resolve_game_path(&self, path: &str) -> String {
        if path == WINE_SCREENSHOT_PATH {
            HOST_SCREENSHOT_PATH.to_string()
        } else {
            path.to_string()
        }
    }
}

#[derive(Default)]
struct ProcessedPaths(std::sync::Mutex<Vec<String>>);

impl crate::GameLogSideEffectObserver for ProcessedPaths {
    fn on_game_log_side_effect(&self, event: &GameLogSideEffectEvent) {
        if let GameLogSideEffectEvent::ScreenshotProcessed(payload) = event {
            self.0.lock().unwrap().push(payload.path.clone());
        }
    }
}

#[test]
fn screenshot_side_effects_use_the_host_path_of_a_logged_wine_path() {
    let store = test_store("screenshot-wine-path");
    store
        .config
        .set_bool("screenshotHelperCopyToClipboard", true)
        .unwrap();
    let host_actions = std::sync::Arc::new(WinePathHostActions::default());
    let processed = std::sync::Arc::new(ProcessedPaths::default());
    let observer: std::sync::Arc<dyn crate::GameLogSideEffectObserver> = processed.clone();
    let sink = GameLogSideEffectSink::new(crate::RuntimeEventBus::new(), Some(observer));
    let author = RuntimeAuthIdentity {
        user_id: "usr_self".to_string(),
        display_name: "Self".to_string(),
    };
    let input = ScreenshotInput {
        game_user_id: Some("usr_self".into()),
        created_at: SHOT_AT.to_string(),
        path: format!("{WINE_SCREENSHOT_PATH}\r\n"),
        snapshot: RuntimeSnapshot {
            location: LOCATION.to_string(),
            world_name: "Live World".to_string(),
            ..RuntimeSnapshot::default()
        },
    };
    let actions: std::sync::Arc<dyn GameLogHostActions> = host_actions.clone();

    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(handle_screenshot(
            &store,
            &store.config,
            actions,
            &sink,
            &author,
            input,
            true,
        ))
        .unwrap();

    assert_eq!(
        *host_actions.metadata_paths.lock().unwrap(),
        [HOST_SCREENSHOT_PATH]
    );
    assert_eq!(
        *host_actions.clipboard_paths.lock().unwrap(),
        [HOST_SCREENSHOT_PATH]
    );
    assert_eq!(*processed.0.lock().unwrap(), [HOST_SCREENSHOT_PATH]);
    assert_eq!(*host_actions.operations.lock().unwrap(), ["copy", "index"]);
    assert_eq!(
        host_actions.metadata.lock().unwrap()[0]["author"]["avatarId"],
        "avtr_12345678-1234-1234-1234-1234567890ab"
    );
}

#[tokio::test]
async fn screenshot_model_belongs_to_the_author_and_is_only_written_for_live_captures() {
    let store = test_store("screenshot-avatar");
    let host = std::sync::Arc::new(WinePathHostActions::default());
    let sink = GameLogSideEffectSink::new(crate::RuntimeEventBus::new(), None);
    let author = RuntimeAuthIdentity {
        user_id: "usr_self".into(),
        display_name: "Self".into(),
    };
    let input = ScreenshotInput {
        game_user_id: Some("usr_self".into()),
        created_at: SHOT_AT.into(),
        path: WINE_SCREENSHOT_PATH.into(),
        snapshot: RuntimeSnapshot {
            location: LOCATION.into(),
            players: vec![
                PlayerState {
                    user_id: "usr_self".into(),
                    display_name: "Self".into(),
                    join_time_ms: None,
                },
                PlayerState {
                    user_id: "usr_other".into(),
                    display_name: "Other".into(),
                    join_time_ms: None,
                },
            ],
            ..RuntimeSnapshot::default()
        },
    };

    for is_live in [true, false] {
        handle_screenshot(
            &store,
            &store.config,
            host.clone(),
            &sink,
            &author,
            input.clone(),
            is_live,
        )
        .await
        .unwrap();
    }

    let metadata = host.metadata.lock().unwrap();
    let avatar_id = "avtr_12345678-1234-1234-1234-1234567890ab";
    assert_eq!(metadata[0]["author"]["avatarId"], avatar_id);
    assert_eq!(metadata[0]["players"][0]["avatarId"], avatar_id);
    assert!(metadata[0]["players"][1].get("avatarId").is_none());
    assert!(metadata[1]["author"].get("avatarId").is_none());
    assert!(metadata[1]["players"][0].get("avatarId").is_none());
    assert_eq!(*host.indexed_paths.lock().unwrap(), [HOST_SCREENSHOT_PATH]);
}

#[tokio::test]
async fn an_unverified_account_or_disabled_helper_only_indexes_and_copies_the_original() {
    let store = test_store("screenshot-account");
    store
        .config
        .set_bool("screenshotHelperCopyToClipboard", true)
        .unwrap();
    store
        .config
        .set_bool("screenshotHelperModifyFilename", true)
        .unwrap();
    let sink = GameLogSideEffectSink::new(crate::RuntimeEventBus::new(), None);
    let author = RuntimeAuthIdentity {
        user_id: "usr_self".into(),
        display_name: "Self".into(),
    };
    for (account, enabled) in [
        (None, true),
        (Some("usr_other"), true),
        (Some("usr_self"), false),
    ] {
        store.config.set_bool("screenshotHelper", enabled).unwrap();
        let host = std::sync::Arc::new(WinePathHostActions::default());
        let input = ScreenshotInput {
            game_user_id: account.map(str::to_owned),
            created_at: SHOT_AT.into(),
            path: WINE_SCREENSHOT_PATH.into(),
            snapshot: RuntimeSnapshot {
                location: LOCATION.into(),
                ..Default::default()
            },
        };
        handle_screenshot(
            &store,
            &store.config,
            host.clone(),
            &sink,
            &author,
            input,
            true,
        )
        .await
        .unwrap();
        assert!(host.metadata_paths.lock().unwrap().is_empty());
        assert_eq!(*host.operations.lock().unwrap(), ["copy", "index"]);
        assert_eq!(*host.indexed_paths.lock().unwrap(), [HOST_SCREENSHOT_PATH]);
    }
}

#[test]
fn avatar_grace_is_measured_from_capture_and_never_waits_on_old_logs() {
    assert_eq!(avatar_settle_delay(Some(1000), 2000).as_millis(), 2000);
    assert_eq!(avatar_settle_delay(Some(1000), 5000).as_millis(), 0);
    assert_eq!(avatar_settle_delay(None, 5000).as_millis(), 0);
}

#[test]
fn capture_time_uses_the_filename_before_the_log_save_time() {
    let capture = chrono::NaiveDate::from_ymd_opt(2026, 12, 11)
        .unwrap()
        .and_hms_milli_opt(10, 0, 0, 825)
        .unwrap();
    let capture = capture.and_local_timezone(chrono::Local).single().unwrap();
    let logged = (capture + chrono::Duration::seconds(3)).to_rfc3339();
    let path = r"C:\VRChat\VRChat_2026-12-11_10-00-00.825_7680x4320.png";
    assert_eq!(
        super::screenshot_capture_time(path, &logged),
        Some(capture.timestamp_millis())
    );
    assert_eq!(
        super::screenshot_capture_time(
            path,
            &(capture - chrono::Duration::seconds(3)).to_rfc3339()
        ),
        Some(capture.timestamp_millis() - 3_000)
    );
    assert_eq!(
        super::screenshot_capture_time("custom.png", &logged),
        parse_event_time_ms(&logged)
    );
}

fn write_finished_visit(store: &TestGameStateStore, time: i64) {
    write_visited_location(
        store,
        time,
        vec![
            join_leave_entry(LOCATION_AT, "OnPlayerJoined", "Me", "usr_me"),
            join_leave_entry(LOCATION_AT, "OnPlayerJoined", "Other", "usr_other"),
            join_leave_entry(SHOT_AT, "OnPlayerLeft", "Other", "usr_other"),
        ],
    );
}

fn backfill_at(
    store: &TestGameStateStore,
    author_id: &str,
    created_at: &str,
    xmp_world_id: &str,
) -> ScreenshotHistoryBackfill {
    let accounts = BTreeMap::from([("usr_me".to_string(), "Me".to_string())]);
    let captured_at = DateTime::parse_from_rfc3339(created_at)
        .unwrap()
        .timestamp_millis();
    screenshot_history_backfill(
        store,
        &accounts,
        "usr_me",
        author_id,
        captured_at,
        xmp_world_id,
    )
    .unwrap()
}

#[test]
fn history_backfill_matches_live_and_does_not_invent_players() {
    let store = test_store("historical");
    write_finished_visit(&store, 60 * 60 * 1000);
    let ScreenshotHistoryBackfill::Metadata(historical) = backfill_at(&store, "", SHOT_AT, "")
    else {
        panic!("expected history metadata");
    };
    let author = RuntimeAuthIdentity {
        user_id: "usr_me".into(),
        display_name: "Me".into(),
    };
    let live = build_metadata(
        &author,
        &context_at(&store, SHOT_AT).unwrap(),
        "wrld_live",
        None,
    );
    assert_eq!(historical["players"], live["players"]);
    assert_eq!(historical["players"].as_array().unwrap().len(), 1);
    assert_eq!(historical["author"], live["author"]);
}

#[test]
fn history_backfill_uses_the_whole_visit_but_not_beyond_it() {
    let store = test_store("historical-span");
    write_finished_visit(&store, 60 * 60 * 1000);
    assert!(matches!(
        backfill_at(&store, "", "2026-04-30T10:59:00.000Z", ""),
        ScreenshotHistoryBackfill::Metadata(_)
    ));
    assert_eq!(
        backfill_at(&store, "", "2026-04-30T11:00:00.000Z", ""),
        ScreenshotHistoryBackfill::NoHistory
    );
}

#[test]
fn history_backfill_rejects_unknown_end_world_mismatch_and_unknown_author() {
    let unfinished = test_store("historical-unfinished");
    write_finished_visit(&unfinished, 0);
    assert_eq!(
        backfill_at(&unfinished, "", SHOT_AT, ""),
        ScreenshotHistoryBackfill::NoHistory
    );

    let store = test_store("historical-guards");
    write_finished_visit(&store, 60 * 60 * 1000);
    assert_eq!(
        backfill_at(&store, "", SHOT_AT, "wrld_other"),
        ScreenshotHistoryBackfill::NoHistory
    );
    assert_eq!(
        backfill_at(&store, "usr_stranger", SHOT_AT, ""),
        ScreenshotHistoryBackfill::UnknownAuthor
    );
}

#[test]
fn history_backfill_skips_a_visit_without_players() {
    let store = test_store("historical-empty");
    write_visited_location(&store, 60 * 60 * 1000, vec![]);
    assert_eq!(
        backfill_at(&store, "", SHOT_AT, ""),
        ScreenshotHistoryBackfill::NoHistory
    );
}

#[tokio::test]
async fn burst_limits_blocking_work_and_drains_all_jobs() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let active = Arc::new(AtomicUsize::new(0));
    let mut tasks = Vec::new();
    for i in 0..12 {
        let count = active.clone();
        tasks.push(tokio::spawn(screenshot_work("test", move || {
            assert!(count.fetch_add(1, Ordering::SeqCst) < 2);
            std::thread::sleep(std::time::Duration::from_millis(5));
            count.fetch_sub(1, Ordering::SeqCst);
            i
        })));
    }
    for (i, task) in tasks.into_iter().enumerate() {
        assert_eq!(task.await.unwrap().unwrap(), i);
    }
    assert_eq!(active.load(Ordering::SeqCst), 0);
}
