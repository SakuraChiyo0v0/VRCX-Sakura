use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use vrcx_0_application_core::{ConfigStore, RuntimeAuthIdentity};
use vrcx_0_contracts::game_log::{GameLogJoinLeaveSnapshot, GameLogLocationSnapshot};

use crate::game_log::host::GameLogHostActions;
use crate::game_log::ingest::ScreenshotInput;
use crate::game_log::runtime_state::{parse_event_time_ms, world_id_from_location};
use crate::{Error, Result};
use crate::{GameLogSideEffectEvent, GameLogSideEffectSink, ScreenshotProcessedPayload};
use vrcx_0_core::screenshots::{
    screenshot_captured_at_ms, AuthorDetail, PlayerDetail, SCREENSHOT_AVATAR_GRACE_MS,
};
use vrcx_0_core::OwnerId;

const FALLBACK_LOCATION_MAX_AGE_MS: i64 = 15 * 60 * 1000;

#[derive(Clone, Debug, Default)]
struct ScreenshotContext {
    location: String,
    world_name: String,
    players: Vec<ScreenshotPlayer>,
}

#[derive(Clone, Debug, Default)]
struct ScreenshotPlayer {
    user_id: String,
    display_name: String,
}

// FIFO permits live inside the blocking task, even when its caller is cancelled.
// Do not occupy a worker or a permit during avatar observation.
async fn screenshot_work<T: Send + 'static>(
    stage: &'static str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let queued = std::time::Instant::now();
    let permit = SLOTS.acquire().await.expect("static screenshot semaphore");
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let started = std::time::Instant::now();
        let result = work();
        tracing::debug!(
            stage,
            queue_ms = started.duration_since(queued).as_millis() as u64,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "screenshot processing"
        );
        result
    })
    .await
    .map_err(|error| Error::Custom(format!("screenshot {stage} task: {error}")))
}

pub async fn handle_screenshot(
    store: &dyn crate::GameLogLocationQueries,
    config: &dyn ConfigStore,
    host_actions: std::sync::Arc<dyn GameLogHostActions>,
    side_effect_sink: &GameLogSideEffectSink,
    author: &RuntimeAuthIdentity,
    input: ScreenshotInput,
    is_live: bool,
) -> Result<()> {
    let logged_path = input.path.trim().to_string();
    if logged_path.is_empty() {
        return Ok(());
    }
    let host_actions_for_resolve = std::sync::Arc::clone(&host_actions);
    let screenshot_path = tokio::task::spawn_blocking(move || {
        host_actions_for_resolve.resolve_game_path(&logged_path)
    })
    .await
    .map_err(|error| Error::Custom(format!("screenshot path task: {error}")))?;

    let screenshot_helper = config.get_bool("screenshotHelper", true)?;
    let modify_filename = config.get_bool("screenshotHelperModifyFilename", false)?;
    let copy_to_clipboard = config.get_bool("screenshotHelperCopyToClipboard", false)?;

    let verified = !author.user_id.is_empty()
        && input.game_user_id.as_deref() == Some(author.user_id.as_str());
    let context = if screenshot_helper && verified {
        screenshot_context(store, &OwnerId::new(author.user_id.clone()), &input)?
    } else {
        None
    };
    let captured_at = is_live
        .then(|| screenshot_capture_time(&screenshot_path, &input.created_at))
        .flatten();
    let delay = if context.is_some() {
        avatar_settle_delay(captured_at, Utc::now().timestamp_millis())
    } else {
        std::time::Duration::ZERO
    };

    // Resolve the final filename before copying. Never make the clipboard wait
    // for the avatar observation window or the gallery's exclusive scan lock.
    let mut next_path = screenshot_path;
    let mut deferred_capture = None;
    if let Some(context) = context {
        let world_id = world_id_from_location(&context.location);
        let author = author.clone();
        let host = std::sync::Arc::clone(&host_actions);
        let defer_avatar = copy_to_clipboard && !delay.is_zero();
        if !defer_avatar && !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        if config.get_bool("screenshotHelper", true)? {
            let path = next_path.clone();
            let written = screenshot_work("metadata", move || -> Result<String> {
                let avatar_id = captured_at
                    .filter(|_| !defer_avatar)
                    .and_then(|time| host.screenshot_avatar_id(&author.user_id, time));
                let metadata = build_metadata(&author, &context, &world_id, avatar_id.as_deref());
                Ok(host.add_screenshot_metadata(
                    &path,
                    &serde_json::to_string(&metadata)?,
                    &world_id,
                    modify_filename,
                ))
            })
            .await??;
            if !written.is_empty() {
                next_path = written;
                deferred_capture = captured_at.filter(|_| defer_avatar);
            }
        }
    }

    if copy_to_clipboard {
        let host = std::sync::Arc::clone(&host_actions);
        let path = next_path.clone();
        screenshot_work("clipboard", move || copy_screenshot(host.as_ref(), &path)).await?;
    }
    if is_live {
        if deferred_capture.is_some() {
            tokio::time::sleep(avatar_settle_delay(
                deferred_capture,
                Utc::now().timestamp_millis(),
            ))
            .await;
            if !config.get_bool("screenshotHelper", true)? {
                deferred_capture = None;
            }
        }
        let path = next_path.clone();
        let user_id = author.user_id.clone();
        let result = screenshot_work("index", move || {
            if let Some(avatar) =
                deferred_capture.and_then(|time| host_actions.screenshot_avatar_id(&user_id, time))
            {
                host_actions.fill_screenshot_avatar(&path, &user_id, &avatar);
            }
            host_actions.index_new_screenshot(&path)
        })
        .await?;
        if let Err(error) = result {
            tracing::warn!(%error, "failed to index new screenshot");
        }
    }

    side_effect_sink.emit(GameLogSideEffectEvent::ScreenshotProcessed(
        ScreenshotProcessedPayload { path: next_path },
    ));
    Ok(())
}

fn copy_screenshot(host: &dyn GameLogHostActions, path: &str) {
    if let Err(error) = host.copy_image_to_clipboard(path) {
        tracing::warn!("failed to copy GameLog screenshot to clipboard: {error}");
    }
}

fn avatar_settle_delay(captured_at: Option<i64>, now: i64) -> std::time::Duration {
    let remaining = captured_at
        .map(|time| {
            time.saturating_add(SCREENSHOT_AVATAR_GRACE_MS)
                .saturating_sub(now)
        })
        .unwrap_or_default()
        .clamp(0, SCREENSHOT_AVATAR_GRACE_MS);
    std::time::Duration::from_millis(remaining as u64)
}

fn screenshot_capture_time(path: &str, logged_at: &str) -> Option<i64> {
    let logged_at_ms = parse_event_time_ms(logged_at);
    let file_name = path.rsplit(['/', '\\']).next()?;
    let file_time = screenshot_captured_at_ms(None, file_name, 0);
    // VRChat names the image at capture, and logs the save after encoding finishes.
    // The log has second precision, so a file timestamp in that second is valid.
    let plausible_file_time =
        file_time > 0 && logged_at_ms.is_none_or(|logged| file_time < logged.saturating_add(1_000));
    if plausible_file_time {
        Some(file_time)
    } else {
        logged_at_ms
    }
}

fn screenshot_context(
    store: &dyn crate::GameLogLocationQueries,
    owner_user_id: &OwnerId,
    input: &ScreenshotInput,
) -> Result<Option<ScreenshotContext>> {
    if !input.snapshot.location.is_empty() {
        return Ok(Some(ScreenshotContext {
            location: input.snapshot.location.clone(),
            world_name: input.snapshot.world_name.clone(),
            players: input
                .snapshot
                .players
                .iter()
                .map(|player| ScreenshotPlayer {
                    user_id: player.user_id.clone(),
                    display_name: player.display_name.clone(),
                })
                .collect(),
        }));
    }

    let Some(location_entry) = store.location_before_or_at(owner_user_id, &input.created_at)?
    else {
        return Ok(None);
    };

    let screenshot_time = DateTime::parse_from_rfc3339(&input.created_at)
        .map(|date| date.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());
    let location_time = DateTime::parse_from_rfc3339(&location_entry.created_at)
        .map(|date| date.with_timezone(&Utc))
        .unwrap_or_else(|_| {
            screenshot_time - Duration::milliseconds(FALLBACK_LOCATION_MAX_AGE_MS + 1)
        });
    if screenshot_time.timestamp_millis() - location_time.timestamp_millis()
        > FALLBACK_LOCATION_MAX_AGE_MS
    {
        return Ok(None);
    }

    let entries = store.join_leave_for_location(
        owner_user_id,
        &location_entry.location,
        &location_entry.created_at,
        &input.created_at,
    )?;
    Ok(Some(replay(location_entry, entries)))
}

#[derive(Debug, PartialEq)]
pub enum ScreenshotHistoryBackfill {
    Metadata(serde_json::Value),
    UnknownAuthor,
    NoHistory,
}

pub fn screenshot_history_backfill(
    store: &dyn crate::GameLogLocationQueries,
    accounts: &BTreeMap<String, String>,
    selected_account: &str,
    author_id: &str,
    captured_at_ms: i64,
    xmp_world_id: &str,
) -> Result<ScreenshotHistoryBackfill> {
    let account = if author_id.is_empty() {
        selected_account
    } else {
        author_id
    };
    let Some(display_name) = accounts.get(account) else {
        return Ok(ScreenshotHistoryBackfill::UnknownAuthor);
    };
    let author = RuntimeAuthIdentity {
        user_id: account.into(),
        display_name: display_name.clone(),
    };
    Ok(
        match history_metadata(store, &author, captured_at_ms, xmp_world_id)? {
            Some(metadata) => ScreenshotHistoryBackfill::Metadata(metadata),
            None => ScreenshotHistoryBackfill::NoHistory,
        },
    )
}

fn history_metadata(
    store: &dyn crate::GameLogLocationQueries,
    author: &RuntimeAuthIdentity,
    captured_at_ms: i64,
    xmp_world_id: &str,
) -> Result<Option<serde_json::Value>> {
    let owner = OwnerId::new(author.user_id.clone());
    let Some(time) = DateTime::from_timestamp_millis(captured_at_ms) else {
        return Ok(None);
    };
    let at = time.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let Some(span) = store.visit_span_at(&owner, &at)? else {
        return Ok(None);
    };
    if !xmp_world_id.is_empty() && xmp_world_id != span.world_id {
        return Ok(None);
    }
    let Ok(start) = DateTime::parse_from_rfc3339(&span.created_at) else {
        return Ok(None);
    };
    let elapsed = captured_at_ms - start.timestamp_millis();
    if elapsed < 0 || elapsed >= span.time_ms {
        return Ok(None);
    }
    let Some(location) = store.location_before_or_at(&owner, &at)? else {
        return Ok(None);
    };
    if location.created_at != span.created_at || location.location.is_empty() {
        return Ok(None);
    }
    let entries =
        store.join_leave_for_location(&owner, &location.location, &location.created_at, &at)?;
    let context = replay(location, entries);
    if context.players.is_empty() {
        return Ok(None);
    }
    Ok(Some(build_metadata(
        author,
        &context,
        &world_id_from_location(&context.location),
        None, // Historical visits do not establish the avatar worn at capture time.
    )))
}

fn replay(
    location_entry: GameLogLocationSnapshot,
    entries: Vec<GameLogJoinLeaveSnapshot>,
) -> ScreenshotContext {
    let mut players = Vec::<ScreenshotPlayer>::new();
    for entry in entries {
        let key = if entry.user_id.is_empty() {
            format!("display:{}", entry.display_name)
        } else {
            entry.user_id.clone()
        };
        if entry.event_type == "OnPlayerJoined" {
            players.retain(|player| {
                let existing_key = if player.user_id.is_empty() {
                    format!("display:{}", player.display_name)
                } else {
                    player.user_id.clone()
                };
                existing_key != key
            });
            players.push(ScreenshotPlayer {
                user_id: entry.user_id,
                display_name: entry.display_name,
            });
        } else if entry.event_type == "OnPlayerLeft" {
            players.retain(|player| {
                let existing_key = if player.user_id.is_empty() {
                    format!("display:{}", player.display_name)
                } else {
                    player.user_id.clone()
                };
                existing_key != key
            });
        }
    }

    ScreenshotContext {
        location: location_entry.location,
        world_name: location_entry.world_name,
        players,
    }
}

fn build_metadata(
    author: &RuntimeAuthIdentity,
    context: &ScreenshotContext,
    world_id: &str,
    avatar_id: Option<&str>,
) -> serde_json::Value {
    serde_json::json!({
        "application": "VRCX-0",
        "version": 1,
        "author": AuthorDetail {
            id: author.user_id.clone(),
            display_name: Some(author.display_name.clone()),
            avatar_id: avatar_id.map(str::to_owned),
        },
        "world": {
            "name": &context.world_name,
            "id": world_id,
            "instanceId": &context.location,
        },
        "players": context.players.iter().map(|player| PlayerDetail {
            id: player.user_id.clone(),
            display_name: player.display_name.clone(),
            avatar_id: avatar_id
                .filter(|_| player.user_id == author.user_id)
                .map(str::to_owned),
            ..Default::default()
        }).collect::<Vec<_>>(),
    })
}

#[cfg(test)]
mod tests;
