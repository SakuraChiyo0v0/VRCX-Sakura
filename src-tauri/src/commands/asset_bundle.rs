#![allow(non_snake_case)]

use crate::commands::blocking::run_blocking;
use crate::commands::host::host_capabilities::{require_host_capability, HostCapability};
use crate::error::AppError;
use crate::state::AppState;
use tauri::State;
use vrcx_0_host_desktop::asset_bundle_cache::{
    self, CacheCheckResult, CacheCleanupItem, CacheCleanupStatus, CacheSnapshot, Entry,
    GameDownload, WorldMapping,
};

#[tauri::command]
#[specta::specta]
pub async fn asset_bundle__scan_inventory() -> Result<CacheSnapshot, AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    run_blocking(
        "scan VRChat cache inventory",
        asset_bundle_cache::scan_inventory,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn asset_bundle__clean_old_versions(
    state: State<'_, AppState>,
    owner: String,
    token: String,
    items: Vec<CacheCleanupItem>,
) -> Result<Vec<CacheCleanupStatus>, AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    let host = state.runtime_host();
    let scope = host
        .require_active_scope("Cache cleanup")
        .map_err(|e| AppError::Custom(e.to_string()))?;
    if scope.current_user_id != owner || host.is_game_running() {
        return Err(AppError::Custom(
            "账号变化或游戏正在运行，请重新核对".into(),
        ));
    }
    run_blocking("clean confirmed world versions", move || {
        asset_bundle_cache::clean_old_versions(&token, &items)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn asset_bundle__stage_world(
    state: State<'_, AppState>,
    owner: String,
    token: String,
    key: WorldMapping,
    entry: Entry,
) -> Result<String, AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    let host = state.runtime_host();
    let scope = host
        .require_active_scope("Stage native world")
        .map_err(|e| AppError::Custom(e.to_string()))?;
    if scope.current_user_id != owner {
        return Err(AppError::Custom("Account changed".into()));
    }
    run_blocking("stage native world in isolated cache", move || {
        asset_bundle_cache::stage_world(&token, &key, &entry)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn asset_bundle__download_test_world(
    state: State<'_, AppState>,
    owner: String,
    id: String,
    key: WorldMapping,
) -> Result<(String, String), AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    Ok(
        match state
            .runtime_host()
            .download_test_world(owner, id, key)
            .await
        {
            Ok(path) => ("done".into(), path),
            Err(reason) => (reason.into(), String::new()),
        },
    )
}

#[tauri::command(async)]
#[specta::specta]
pub fn asset_bundle__world_transfer_progress(
    state: State<'_, AppState>,
    id: String,
    cancel: bool,
) -> (u32, u32) {
    let [received, total] = state.runtime_host().world_transfer_progress(&id, cancel);
    (received, total)
}

#[tauri::command]
#[specta::specta]
pub async fn asset_bundle__recent_downloads() -> Result<Vec<GameDownload>, AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    run_blocking(
        "read VRChat download summaries",
        asset_bundle_cache::recent_downloads,
    )
    .await
}

#[tauri::command(async)]
#[specta::specta]
pub fn asset_bundle__get_vrchat_cache_full_location(
    file_id: String,
    file_version: i32,
    variant: String,
    variant_version: i32,
) -> Result<String, AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    Ok(asset_bundle_cache::get_vrchat_cache_full_location(
        &file_id,
        file_version,
        &variant,
        variant_version,
    ))
}

#[tauri::command]
#[specta::specta]
pub async fn asset_bundle__check_vrchat_cache(
    file_id: String,
    file_version: i32,
    variant: String,
    variant_version: i32,
) -> Result<CacheCheckResult, AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    run_blocking("asset bundle cache check", move || {
        Ok::<_, AppError>(asset_bundle_cache::check_vrchat_cache(
            &file_id,
            file_version,
            &variant,
            variant_version,
        ))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn asset_bundle__delete_cache(
    file_id: String,
    file_version: i32,
    variant: String,
    variant_version: i32,
) -> Result<(), AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    run_blocking("asset bundle cache delete", move || {
        asset_bundle_cache::delete_cache(&file_id, file_version, &variant, variant_version)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn asset_bundle__delete_all_cache() -> Result<(), AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    run_blocking(
        "asset bundle cache clear",
        asset_bundle_cache::delete_all_cache,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn asset_bundle__sweep_cache_to_size(
    max_size_bytes: i64,
) -> Result<Vec<String>, AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    run_blocking("asset bundle cache sweep", move || {
        Ok::<_, AppError>(asset_bundle_cache::sweep_cache_to_size(max_size_bytes))
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn asset_bundle__get_cache_size() -> Result<i64, AppError> {
    require_host_capability(HostCapability::VrchatPathDiscovery)?;
    run_blocking("asset bundle cache size", || {
        Ok::<_, AppError>(asset_bundle_cache::cache_size())
    })
    .await
}
