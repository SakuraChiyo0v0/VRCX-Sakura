#![allow(non_snake_case)]

use tauri::{AppHandle, State};
use vrcx_0_runtime_host_desktop::voice_chatbox::{
    VoiceDevice, VoiceIssue, VoiceKeyUpdate, VoiceSettings, VoiceSnapshot,
};

use crate::state::AppState;

#[tauri::command(async)]
#[specta::specta]
pub fn app__voice_chatbox_snapshot(state: State<'_, AppState>) -> VoiceSnapshot {
    state.runtime_host().voice_chatbox().snapshot()
}

#[tauri::command]
#[specta::specta]
pub async fn app__voice_chatbox_devices(
    state: State<'_, AppState>,
) -> Result<Vec<VoiceDevice>, VoiceIssue> {
    let voice = state.runtime_host().voice_chatbox();
    tauri::async_runtime::spawn_blocking(move || voice.devices())
        .await
        .map_err(|_| VoiceIssue::DeviceUnavailable)?
}

#[tauri::command]
#[specta::specta]
pub async fn app__voice_chatbox_save(
    app: AppHandle,
    settings: VoiceSettings,
    key: VoiceKeyUpdate,
) -> Result<(), VoiceIssue> {
    tauri::async_runtime::spawn_blocking(move || {
        crate::bootstrap::voice_shortcut::save(&app, settings, key)
    })
    .await
    .map_err(|_| VoiceIssue::Storage)?
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__voice_chatbox_send(state: State<'_, AppState>, id: u32) -> Result<(), VoiceIssue> {
    state.runtime_host().voice_chatbox().send_preview(id)
}
