#![allow(non_snake_case)]

use std::{fmt::Display, time::Duration};

use tauri::{AppHandle, Emitter, Manager, State};
use vrcx_0_application::profile::ProfileRestoreValidationOutcome;
use vrcx_0_runtime_host_desktop::dataset_sync::{
    CacheCleanupItem, CacheCleanupStatus, CacheSnapshot, CollectorStatus, CollectorSwitch,
    DatabaseConnectionInput, DatasetBackup, DatasetConflict, DatasetDedupPreview,
    DatasetDedupResult, DatasetPhase, DatasetPreview, DatasetResolution, DatasetStatus,
    DatasetUploads, StoreList, WorldMapping,
};

use crate::{error::AppError, state::AppState};
use vrcx_0_runtime_host_desktop::dataset_sync::{
    ArchiveStatus, GalleryLibrary, GalleryPhoto, GalleryRequest,
};

const CHANGE_EVENT: &str = "dataset-sync-local-changed";

pub(crate) fn gallery_scope<'a>(
    state: &'a AppState,
    owner: &str,
) -> Result<impl Fn() -> bool + 'a, AppError> {
    let host = state.runtime_host();
    let scope = host
        .require_active_scope("Shared gallery")
        .map_err(custom)?;
    if scope.current_user_id != owner {
        return Err(custom("当前账号已经变化"));
    }
    Ok(move || host.auth_scope_snapshot().generation_matches(&scope))
}

#[tauri::command]
#[specta::specta]
pub async fn app__linked_screenshots(
    state: State<'_, AppState>,
    owner: String,
    kind: String,
    id: String,
) -> Result<Option<Vec<vrcx_0_core::screenshots::ScreenshotLibraryImage>>, AppError> {
    use vrcx_0_host_desktop::host_capabilities::{require_host_capability, HostCapability};
    require_host_capability(HostCapability::ScreenshotCache)?;
    let active = gallery_scope(&state, &owner)?;
    let host = state.runtime_host();
    let rows = host
        .dataset_sync()
        .linked_screenshots(host.screenshots(), &owner, &kind, &id, None)
        .await
        .map_err(custom)?;
    if !active() {
        return Err(custom("当前账号已经变化"));
    }
    Ok(rows)
}

#[tauri::command]
#[specta::specta]
pub async fn app__gallery_libraries(
    state: State<'_, AppState>,
    owner: String,
) -> Result<Vec<GalleryLibrary>, AppError> {
    let active = gallery_scope(&state, &owner)?;
    let rows = state
        .runtime_host()
        .dataset_sync()
        .gallery_libraries(&owner)
        .await
        .map_err(custom)?;
    if !active() {
        return Err(custom("当前账号已经变化"));
    }
    Ok(rows)
}

#[tauri::command]
#[specta::specta]
pub async fn app__gallery_page(
    state: State<'_, AppState>,
    owner: String,
    query: GalleryRequest,
) -> Result<Vec<GalleryPhoto>, AppError> {
    let active = gallery_scope(&state, &owner)?;
    let rows = state
        .runtime_host()
        .dataset_sync()
        .gallery_page(&owner, query)
        .await
        .map_err(custom)?;
    if !active() {
        return Err(custom("当前账号已经变化"));
    }
    Ok(rows)
}

#[tauri::command]
#[specta::specta]
pub async fn app__gallery_mount(
    app: AppHandle,
    state: State<'_, AppState>,
    owner: String,
    workspace: String,
    library: String,
) -> Result<bool, AppError> {
    use tauri_plugin_dialog::DialogExt;
    let active = gallery_scope(&state, &owner)?;
    let Some(folder) = crate::commands::host::dialog::pick_folder(app.dialog().file()).await else {
        return Ok(false);
    };
    if !active() {
        return Err(custom("当前账号已经变化"));
    }
    state
        .runtime_host()
        .dataset_sync()
        .set_gallery_mount(
            &owner,
            &workspace,
            &library,
            folder.into_path().map_err(custom)?,
            active,
        )
        .await
        .map_err(custom)?;
    Ok(true)
}

#[tauri::command]
#[specta::specta]
pub async fn app__gallery_bytes(
    state: State<'_, AppState>,
    owner: String,
    workspace: String,
    library: String,
    sha: String,
    thumbnail: bool,
) -> Result<tauri::ipc::Response, AppError> {
    let active = gallery_scope(&state, &owner)?;
    let bytes = state
        .runtime_host()
        .dataset_sync()
        .gallery_bytes(&owner, &workspace, &library, sha, thumbnail)
        .await
        .map_err(custom)?;
    if !active() {
        return Err(custom("当前账号已经变化"));
    }
    Ok(tauri::ipc::Response::new(bytes))
}

fn custom(error: impl Display) -> AppError {
    AppError::Custom(error.to_string())
}

fn emit_if_changed(app: &AppHandle, status: &DatasetStatus) {
    let changed = app.try_state::<AppState>().is_some_and(|state| {
        state
            .runtime_host()
            .dataset_sync()
            .take_collection_changed()
    });
    if changed || status.applied_local > 0 {
        emit_local_changed(app);
    }
}

fn emit_local_changed(app: &AppHandle) {
    let preferences_changed = app.try_state::<AppState>().is_some_and(|state| {
        state.runtime_host().invalidate_quick_search_working_set();
        state
            .runtime_host()
            .dataset_sync()
            .take_preferences_changed()
    });
    if let Err(error) = app.emit(CHANGE_EVENT, preferences_changed) {
        tracing::warn!(%error, "failed to notify the UI of local dataset changes");
    }
}

pub(crate) fn start_worker(app: AppHandle) {
    start_archive_worker(app.clone());
    tauri::async_runtime::spawn(async move {
        let mut delay = 30;
        loop {
            tokio::time::sleep(Duration::from_secs(delay)).await;
            let Some(state) = app.try_state::<AppState>() else {
                return;
            };
            let runtime = state.runtime_host().dataset_sync();
            if !runtime.has_connection() {
                delay = 30;
                continue;
            }
            let ready_to_sync = runtime.status().await.is_ok_and(|status| {
                status.target.is_some() && !matches!(status.phase, DatasetPhase::Paused)
            });
            if !ready_to_sync {
                delay = 30;
                continue;
            }
            match runtime.sync_now().await {
                Ok(status) => {
                    emit_if_changed(&app, &status);
                    delay = if matches!(status.phase, DatasetPhase::Error) {
                        (delay * 2).min(300)
                    } else {
                        30
                    };
                }
                Err(_) => {
                    tracing::warn!("dataset synchronization failed");
                    delay = (delay * 2).min(300);
                }
            }
        }
    });
}

fn start_archive_worker(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut delay = 30;
        loop {
            tokio::time::sleep(Duration::from_secs(delay)).await;
            let handle = app.clone();
            let result = tauri::async_runtime::spawn_blocking(move || {
                let Some(state) = handle.try_state::<AppState>() else {
                    return Ok(());
                };
                let host = state.runtime_host();
                let Ok(scope) = host.require_active_scope("Screenshot archive") else {
                    return Ok(());
                };
                if !host.dataset_sync().has_connection() {
                    return Ok(());
                }
                tauri::async_runtime::block_on(host.dataset_sync().archive_tick(
                    host.screenshots(),
                    &scope.current_user_id,
                    || host.auth_scope_snapshot().generation_matches(&scope),
                ))
            })
            .await;
            delay = if matches!(result, Ok(Ok(()))) {
                30
            } else {
                tracing::warn!("Screenshot archive pending retry");
                (delay * 2).min(300)
            };
        }
    });
}

#[tauri::command]
#[specta::specta]
pub async fn app__screenshot_archive_status(
    state: State<'_, AppState>,
    owner: String,
) -> Result<ArchiveStatus, AppError> {
    let host = state.runtime_host();
    let scope = host
        .require_active_scope("Screenshot archive")
        .map_err(custom)?;
    if scope.current_user_id != owner {
        return Err(custom("当前账号已经变化"));
    }
    if host.screenshots().is_network_photo_root() {
        let info = host
            .dataset_sync()
            .nas_photo_status(host.screenshots())
            .await
            .map_err(custom)?;
        if !host.auth_scope_snapshot().generation_matches(&scope) {
            return Err(custom("当前账号已经变化"));
        }
        return Ok(info);
    }
    host.dataset_sync()
        .screenshot_archive_status(&owner)
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__set_screenshot_archive(
    app: AppHandle,
    state: State<'_, AppState>,
    owner: String,
    workspace: String,
    enabled: bool,
    players: bool,
    room: bool,
) -> Result<Option<ArchiveStatus>, AppError> {
    use tauri_plugin_dialog::DialogExt;
    let host = state.runtime_host();
    let scope = host
        .require_active_scope("Screenshot archive")
        .map_err(custom)?;
    if scope.current_user_id != owner {
        return Err(custom("当前账号已经变化"));
    }
    if enabled && host.screenshots().is_network_photo_root() {
        return Err(custom("NAS 主图库仅同步元数据"));
    }
    let target = if enabled {
        let Some(folder) = crate::commands::host::dialog::pick_folder(app.dialog().file()).await
        else {
            return Ok(None);
        };
        Some((folder.into_path().map_err(custom)?, players, room))
    } else {
        None
    };
    let active = || host.auth_scope_snapshot().generation_matches(&scope);
    let result = host
        .dataset_sync()
        .configure_archive(host.screenshots(), &owner, &workspace, target, active)
        .await
        .map_err(custom)?;
    if !active() {
        return Err(custom("当前账号已经变化"));
    }
    Ok(Some(result))
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_cache_stores(
    state: State<'_, AppState>,
    owner: String,
) -> Result<StoreList, AppError> {
    let host = state.runtime_host();
    let scope = host.require_active_scope("Cache catalog").map_err(custom)?;
    if scope.current_user_id != owner {
        return Err(custom("当前账号已经变化"));
    }
    let outcome = host
        .dataset_sync()
        .cache_stores(&owner)
        .await
        .map_err(custom);
    if !host.auth_scope_snapshot().generation_matches(&scope) {
        return Err(custom("当前账号已经变化"));
    }
    outcome
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_cache_snapshot(
    state: State<'_, AppState>,
    owner: String,
    workspace: String,
    store: String,
) -> Result<CacheSnapshot, AppError> {
    let host = state.runtime_host();
    let scope = host.require_active_scope("Cache catalog").map_err(custom)?;
    if scope.current_user_id != owner {
        return Err(custom("当前账号已经变化"));
    }
    let outcome = host
        .dataset_sync()
        .cache_snapshot(&workspace, &owner, &store)
        .await
        .map_err(custom);
    if !host.auth_scope_snapshot().generation_matches(&scope) {
        return Err(custom("当前账号已经变化"));
    }
    outcome
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_clean_cache_versions(
    state: State<'_, AppState>,
    owner: String,
    workspace: String,
    store: String,
    token: String,
    items: Vec<CacheCleanupItem>,
) -> Result<Vec<CacheCleanupStatus>, AppError> {
    let host = state.runtime_host();
    let scope = host.require_active_scope("Cache cleanup").map_err(custom)?;
    if scope.current_user_id != owner || host.is_game_running() {
        return Err(custom("账号变化或游戏正在运行，请重新核对"));
    }
    host.dataset_sync()
        .clean_cache_versions(&workspace, &owner, &store, &token, &items, || {
            host.auth_scope_snapshot().generation_matches(&scope)
        })
        .await
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_remember_cache_worlds(
    state: State<'_, AppState>,
    owner: String,
    workspace: String,
    store: String,
    values: Vec<WorldMapping>,
) -> Result<(), AppError> {
    let host = state.runtime_host();
    let scope = host.require_active_scope("Cache catalog").map_err(custom)?;
    if scope.current_user_id != owner {
        return Err(custom("当前账号已经变化"));
    }
    let outcome = host
        .dataset_sync()
        .remember_cache_worlds(&workspace, &owner, &store, &values, || {
            host.auth_scope_snapshot().generation_matches(&scope)
        })
        .await
        .map_err(custom);
    if !host.auth_scope_snapshot().generation_matches(&scope) {
        return Err(custom("当前账号已经变化"));
    }
    outcome
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_collector_status(
    app: AppHandle,
    state: State<'_, AppState>,
    owner: String,
) -> Result<CollectorStatus, AppError> {
    let host = state.runtime_host();
    let scope = host.require_active_scope("Collector").map_err(custom)?;
    if scope.current_user_id != owner {
        return Err(custom("当前账号已经变化"));
    }
    let status = host
        .dataset_sync()
        .collector_status(&owner, host.feed_logger().conflicts_with_collection(&owner))
        .await
        .map_err(custom)?;
    if host.dataset_sync().take_collection_changed() {
        emit_local_changed(&app);
    }
    if !host.auth_scope_snapshot().generation_matches(&scope) {
        return Err(custom("当前账号已经变化"));
    }
    Ok(status)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_set_collector(
    app: AppHandle,
    state: State<'_, AppState>,
    owner: String,
    workspace: String,
    device: String,
    generation: String,
    enabled: bool,
) -> Result<CollectorStatus, AppError> {
    let host = state.runtime_host();
    let scope = host.require_active_scope("Collector").map_err(custom)?;
    if scope.current_user_id != owner {
        return Err(custom("当前账号已经变化"));
    }
    let request = CollectorSwitch {
        owner: owner.clone(),
        workspace,
        device,
        generation,
        enabled,
    };
    let outcome = host
        .dataset_sync()
        .switch_collector(request, || {
            host.auth_scope_snapshot().generation_matches(&scope)
                && (!enabled || !host.feed_logger().conflicts_with_collection(&owner))
        })
        .await;
    host.dataset_sync().take_collection_changed();
    emit_local_changed(&app);
    outcome.map_err(custom)?;
    app__dataset_sync_collector_status(app, state, owner).await
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_status(
    state: State<'_, AppState>,
) -> Result<DatasetStatus, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .status()
        .await
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_connect(
    state: State<'_, AppState>,
    input: DatabaseConnectionInput,
) -> Result<DatasetPreview, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .connect(input)
        .await
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_confirm_connect(
    app: AppHandle,
    state: State<'_, AppState>,
    preview_token: String,
    uploads: DatasetUploads,
) -> Result<DatasetStatus, AppError> {
    let status = state
        .runtime_host()
        .dataset_sync()
        .confirm_connect(preview_token, uploads)
        .await
        .map_err(custom)?;
    emit_if_changed(&app, &status);
    Ok(status)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_sync_now(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<DatasetStatus, AppError> {
    let status = state
        .runtime_host()
        .dataset_sync()
        .sync_now()
        .await
        .map_err(custom)?;
    emit_if_changed(&app, &status);
    Ok(status)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_dedup_preview(
    state: State<'_, AppState>,
) -> Result<DatasetDedupPreview, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .preview_dedup()
        .await
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_dedup_confirm(
    app: AppHandle,
    state: State<'_, AppState>,
    token: String,
    selected: Vec<u32>,
) -> Result<DatasetDedupResult, AppError> {
    let result = state
        .runtime_host()
        .dataset_sync()
        .confirm_dedup(token, selected)
        .await
        .map_err(custom)?;
    if result.local_changed {
        emit_local_changed(&app);
    }
    Ok(result)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_pause(
    state: State<'_, AppState>,
    paused: bool,
) -> Result<DatasetStatus, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .pause(paused)
        .await
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_set_uploads(
    uploads: DatasetUploads,
    state: State<'_, AppState>,
) -> Result<DatasetStatus, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .set_uploads(uploads)
        .await
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_disconnect(
    state: State<'_, AppState>,
) -> Result<DatasetStatus, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .disconnect()
        .await
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_conflicts(
    offset: u32,
    state: State<'_, AppState>,
) -> Result<Vec<DatasetConflict>, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .conflicts(offset)
        .await
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_resolve(
    app: AppHandle,
    state: State<'_, AppState>,
    dataset: String,
    key: String,
    revision: String,
    choice: DatasetResolution,
) -> Result<DatasetStatus, AppError> {
    let status = state
        .runtime_host()
        .dataset_sync()
        .resolve(dataset, key, revision, choice)
        .await
        .map_err(custom)?;
    emit_if_changed(&app, &status);
    Ok(status)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_backup_create(
    state: State<'_, AppState>,
) -> Result<DatasetBackup, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .create_backup()
        .await
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_backups(
    state: State<'_, AppState>,
) -> Result<Vec<DatasetBackup>, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .backups()
        .await
        .map_err(custom)
}

#[tauri::command]
#[specta::specta]
pub async fn app__dataset_sync_backup_stage(
    state: State<'_, AppState>,
    id: String,
) -> Result<ProfileRestoreValidationOutcome, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .stage_backup(id)
        .await
        .map_err(custom)
}
