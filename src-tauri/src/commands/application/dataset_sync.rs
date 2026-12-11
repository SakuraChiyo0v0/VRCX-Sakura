#![allow(non_snake_case)]

use std::{fmt::Display, time::Duration};

use tauri::{AppHandle, Emitter, Manager, State};
use vrcx_0_application::profile::ProfileRestoreValidationOutcome;
use vrcx_0_runtime_host_desktop::dataset_sync::{
    DatabaseConnectionInput, DatasetBackup, DatasetConflict, DatasetDedupPreview,
    DatasetDedupResult, DatasetPhase, DatasetPreview, DatasetResolution, DatasetStatus,
};

use crate::{error::AppError, state::AppState};

const CHANGE_EVENT: &str = "dataset-sync-local-changed";

fn custom(error: impl Display) -> AppError {
    AppError::Custom(error.to_string())
}

fn emit_if_changed(app: &AppHandle, status: &DatasetStatus) {
    if status.applied_local > 0 {
        emit_local_changed(app);
    }
}

fn emit_local_changed(app: &AppHandle) {
    if let Some(state) = app.try_state::<AppState>() {
        state.runtime_host().invalidate_quick_search_working_set();
    }
    if let Err(error) = app.emit(CHANGE_EVENT, ()) {
        tracing::warn!(%error, "failed to notify the UI of local dataset changes");
    }
}

pub(crate) fn start_worker(app: AppHandle) {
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
) -> Result<DatasetStatus, AppError> {
    let status = state
        .runtime_host()
        .dataset_sync()
        .confirm_connect(preview_token)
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
) -> Result<DatasetDedupResult, AppError> {
    let result = state
        .runtime_host()
        .dataset_sync()
        .confirm_dedup(token)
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
pub async fn app__dataset_sync_enable_profile_history(
    state: State<'_, AppState>,
) -> Result<DatasetStatus, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .enable_profile_history_upload()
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
    state: State<'_, AppState>,
) -> Result<Vec<DatasetConflict>, AppError> {
    state
        .runtime_host()
        .dataset_sync()
        .conflicts()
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
