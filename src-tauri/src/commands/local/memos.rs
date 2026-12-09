#![allow(non_snake_case)]

use tauri::State;

use crate::commands::blocking::run_blocking;
use crate::error::AppError;
use crate::state::AppState;

use vrcx_0_contracts::memos::{
    AvatarMemoOutput, MemoSaveResult, UserMemoOutput, UserNoteOutput, WorldMemoOutput,
};
use vrcx_0_core::OwnerId;

#[tauri::command(async)]
#[specta::specta]
pub fn app__memo_get_avatar(
    state: State<'_, AppState>,
    avatar_id: String,
) -> Result<Option<AvatarMemoOutput>, AppError> {
    state
        .runtime_host()
        .local_data()
        .memo_get_avatar(avatar_id)
        .map_err(AppError::from)
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__memo_get_user(
    state: State<'_, AppState>,
    user_id: String,
) -> Result<Option<UserMemoOutput>, AppError> {
    state
        .runtime_host()
        .local_data()
        .memo_get_user(user_id)
        .map_err(AppError::from)
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__memo_get_world(
    state: State<'_, AppState>,
    world_id: String,
) -> Result<Option<WorldMemoOutput>, AppError> {
    state
        .runtime_host()
        .local_data()
        .memo_get_world(world_id)
        .map_err(AppError::from)
}

#[tauri::command]
#[specta::specta]
pub async fn app__memo_list_user_notes(
    state: State<'_, AppState>,
    owner_user_id: OwnerId,
) -> Result<Vec<UserNoteOutput>, AppError> {
    let local_data = state.runtime_host().local_data().clone();
    run_blocking("memo list user notes", move || {
        local_data.memo_list_user_notes(owner_user_id)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn app__memo_list_users(
    state: State<'_, AppState>,
) -> Result<Vec<UserMemoOutput>, AppError> {
    let local_data = state.runtime_host().local_data().clone();
    run_blocking("memo list users", move || local_data.memo_list_users()).await
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__memo_save_avatar(
    state: State<'_, AppState>,
    avatar_id: String,
    memo: String,
) -> Result<MemoSaveResult, AppError> {
    state
        .runtime_host()
        .local_data()
        .memo_save_avatar(avatar_id, memo)
        .map_err(AppError::from)
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__memo_save_user(
    state: State<'_, AppState>,
    user_id: String,
    memo: String,
) -> Result<MemoSaveResult, AppError> {
    state
        .runtime_host()
        .local_data()
        .memo_save_user(user_id, memo)
        .map_err(AppError::from)
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__memo_save_user_checked(
    state: State<'_, AppState>,
    user_id: String,
    memo: String,
    expected_edited_at: Option<String>,
    expected_memo: Option<String>,
) -> Result<MemoSaveResult, AppError> {
    let runtime = state.runtime_host();
    if runtime.dataset_sync().has_connection() {
        runtime
            .dataset_sync()
            .save_user_memo_checked(
                user_id,
                memo,
                expected_edited_at.as_deref(),
                expected_memo.as_deref(),
            )
            .map_err(checked_save_error)
    } else {
        runtime
            .local_data()
            .memo_save_user(user_id, memo)
            .map_err(AppError::from)
    }
}

fn checked_save_error(error: vrcx_0_runtime_host_desktop::dataset_sync::DatasetError) -> AppError {
    match error {
        vrcx_0_runtime_host_desktop::dataset_sync::DatasetError::MemoEditConflict => {
            AppError::MemoSyncStale(error.to_string())
        }
        _ => AppError::Custom(error.to_string()),
    }
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__memo_save_avatar_checked(
    state: State<'_, AppState>,
    avatar_id: String,
    memo: String,
    expected_memo: String,
) -> Result<MemoSaveResult, AppError> {
    let runtime = state.runtime_host();
    if runtime.dataset_sync().has_connection() {
        runtime
            .dataset_sync()
            .save_avatar_memo_checked(avatar_id, memo, &expected_memo)
            .map_err(checked_save_error)
    } else {
        runtime
            .local_data()
            .memo_save_avatar(avatar_id, memo)
            .map_err(AppError::from)
    }
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__memo_save_world(
    state: State<'_, AppState>,
    world_id: String,
    memo: String,
) -> Result<MemoSaveResult, AppError> {
    state
        .runtime_host()
        .local_data()
        .memo_save_world(world_id, memo)
        .map_err(AppError::from)
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__memo_save_world_checked(
    state: State<'_, AppState>,
    world_id: String,
    memo: String,
    expected_memo: String,
) -> Result<MemoSaveResult, AppError> {
    let runtime = state.runtime_host();
    if runtime.dataset_sync().has_connection() {
        runtime
            .dataset_sync()
            .save_world_memo_checked(world_id, memo, &expected_memo)
            .map_err(checked_save_error)
    } else {
        runtime
            .local_data()
            .memo_save_world(world_id, memo)
            .map_err(AppError::from)
    }
}
