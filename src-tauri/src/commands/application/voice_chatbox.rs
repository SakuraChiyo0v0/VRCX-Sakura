#![allow(non_snake_case)]

use tauri::State;
use vrcx_0_runtime_host_desktop::voice_chatbox::{
    VoiceBaiduCredentials, VoiceDevice, VoiceIssue, VoiceListenerStatus, VoiceListeningMode,
    VoiceSettings, VoiceSnapshot,
};

use crate::state::AppState;

#[tauri::command(async)]
#[specta::specta]
pub fn app__voice_chatbox_snapshot(state: State<'_, AppState>) -> VoiceSnapshot {
    state.runtime_host().voice_chatbox().snapshot()
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__voice_chatbox_listener_status(state: State<'_, AppState>) -> VoiceListenerStatus {
    state.runtime_host().voice_chatbox().listener_status()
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
    baidu_credentials: Option<VoiceBaiduCredentials>,
) -> Result<(), VoiceIssue> {
    let voice = state.runtime_host().voice_chatbox();
    tauri::async_runtime::spawn_blocking(move || voice.save(settings, baidu_credentials))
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
pub fn app__voice_tts_speak(
    state: State<'_, AppState>,
    text: String,
    voice_id: Option<String>,
    volume: u8,
) -> Result<(), VoiceIssue> {
    state
        .runtime_host()
        .voice_chatbox()
        .speak(&text, voice_id.as_deref(), volume)
}

#[tauri::command(async)]
#[specta::specta]
pub fn app__voice_tts_playing(state: State<'_, AppState>) -> bool {
    state.runtime_host().voice_chatbox().tts_playing()
}
