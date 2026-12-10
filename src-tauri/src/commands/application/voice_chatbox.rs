#![allow(non_snake_case)]

use tauri::State;
use vrcx_0_runtime_host_desktop::voice_chatbox::{
    VoiceDevice, VoiceIssue, VoiceKeyUpdate, VoiceListeningMode, VoiceSettings, VoiceSnapshot,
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
    state: State<'_, AppState>,
    settings: VoiceSettings,
    key: VoiceKeyUpdate,
) -> Result<(), VoiceIssue> {
    let voice = state.runtime_host().voice_chatbox();
    tauri::async_runtime::spawn_blocking(move || voice.save(settings, key))
        .await
        .map_err(|_| VoiceIssue::Storage)?
}

#[tauri::command]
#[specta::specta]
pub async fn app__voice_chatbox_start(
    state: State<'_, AppState>,
    mode: VoiceListeningMode,
) -> Result<(), VoiceIssue> {
    #[cfg(all(windows, feature = "sakura-build"))]
    return state.runtime_host().voice_chatbox().start_listening(mode);
    #[cfg(not(all(windows, feature = "sakura-build")))]
    {
        let _ = (state, mode);
        Err(VoiceIssue::Unsupported)
    }
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__voice_chatbox_stop(state: State<'_, AppState>) {
    state.runtime_host().voice_chatbox().stop_listening();
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__voice_chatbox_send(
    state: State<'_, AppState>,
    id: u32,
    translation: Option<String>,
) -> Result<(), VoiceIssue> {
    state
        .runtime_host()
        .voice_chatbox()
        .send_preview(id, translation.as_deref())
}

#[tauri::command]
#[specta::specta]
pub async fn app__voice_chatbox_google_translate(
    state: State<'_, AppState>,
    text: String,
    target: String,
) -> Result<String, VoiceIssue> {
    #[cfg(all(windows, feature = "sakura-build"))]
    return state
        .runtime_host()
        .voice_chatbox()
        .translate_kikitan_text(&text, &target)
        .await;
    #[cfg(not(all(windows, feature = "sakura-build")))]
    {
        let _ = (state, text, target);
        Err(VoiceIssue::Unsupported)
    }
}
