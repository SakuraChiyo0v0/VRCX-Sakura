#![allow(non_snake_case)]

use tauri::State;

use crate::commands::blocking::run_blocking;
use crate::error::AppError;
use crate::state::AppState;

use vrcx_0_contracts::friend_log::{
    FriendLogCurrentOutput, FriendLogHistoryEntryInput, FriendLogHistoryOutput,
    FriendLogHistoryQueryInput, FriendNumberPreview, FriendNumberSource,
};
use vrcx_0_contracts::profile_bio::ProfileBioOutput;
use vrcx_0_contracts::profile_history::{ProfileHistoryPage, ProfileHistoryQuery};
use vrcx_0_core::OwnerId;

#[tauri::command]
#[specta::specta]
pub async fn app__friend_numbers_save(state: State<'_, AppState>) -> Result<bool, AppError> {
    let local_data = state.runtime_host().local_data().clone();
    run_blocking("save friend numbers", move || {
        local_data.save_friend_numbers()
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn app__friend_numbers_preview(
    state: State<'_, AppState>,
    source: FriendNumberSource,
) -> Result<Option<FriendNumberPreview>, AppError> {
    let local_data = state.runtime_host().local_data().clone();
    run_blocking("preview friend numbers", move || {
        local_data.preview_friend_numbers(source)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn app__friend_numbers_restore(
    state: State<'_, AppState>,
    source: FriendNumberSource,
    token: String,
) -> Result<(), AppError> {
    let local_data = state.runtime_host().local_data().clone();
    run_blocking("restore friend numbers", move || {
        local_data.restore_friend_numbers(source, token)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn app__friend_log_current_list(
    state: State<'_, AppState>,
    user_id: String,
) -> Result<Vec<FriendLogCurrentOutput>, AppError> {
    let local_data = state.runtime_host().local_data().clone();
    run_blocking("friend log current list", move || {
        local_data.friend_log_current_list(user_id)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn app__friend_log_history_delete(
    state: State<'_, AppState>,
    user_id: String,
    entry: FriendLogHistoryEntryInput,
) -> Result<i64, AppError> {
    let local_data = state.runtime_host().local_data().clone();
    run_blocking("friend log history delete", move || {
        local_data.friend_log_history_delete(user_id, entry)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn app__friend_log_history_query(
    state: State<'_, AppState>,
    query: FriendLogHistoryQueryInput,
) -> Result<Vec<FriendLogHistoryOutput>, AppError> {
    let local_data = state.runtime_host().local_data().clone();
    run_blocking("friend log history query", move || {
        local_data.friend_log_history_query(query)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn app__profile_history_query(
    state: State<'_, AppState>,
    query: ProfileHistoryQuery,
) -> Result<ProfileHistoryPage, AppError> {
    let local_data = state.runtime_host().local_data().clone();
    run_blocking("profile history query", move || {
        local_data.profile_history(query)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn app__friend_profile_bio_list(
    state: State<'_, AppState>,
    owner_user_id: OwnerId,
) -> Result<Vec<ProfileBioOutput>, AppError> {
    let local_data = state.runtime_host().local_data().clone();
    run_blocking("friend profile bio list", move || {
        local_data.profile_bio_list(owner_user_id)
    })
    .await
}
