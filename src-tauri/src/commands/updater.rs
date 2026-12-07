use std::sync::atomic::Ordering;

use tauri::{AppHandle, State};

use crate::error::AppResult;
use crate::models::events::EVENT_STATE_CHANGED;
use crate::models::state::AppState;
use crate::system::tray::emit_if_window_open;
use crate::updater::{
    build_current_version_patch_notes, check_for_updates_internal, clear_saved_patch_notes,
    detect_install_mode, download_and_install_update_internal, PatchNotesPayload, UpdateInfo,
    UpdaterStatusSnapshot, CURRENT_VERSION,
};

#[tauri::command]
pub async fn get_updater_status(state: State<'_, AppState>) -> AppResult<UpdaterStatusSnapshot> {
    let update_info = state.updater_info.read().await.clone();
    let update_in_progress = state.update_in_progress.load(Ordering::Relaxed);
    let pending_whats_new = state.pending_whats_new.read().await.clone();
    let last_checked_at = *state.updater_last_checked_at.read().await;

    Ok(UpdaterStatusSnapshot {
        current_version: CURRENT_VERSION.to_string(),
        install_mode: detect_install_mode(),
        update_info,
        update_in_progress,
        pending_whats_new,
        last_checked_at,
    })
}

#[tauri::command]
pub async fn check_for_updates_now(app: AppHandle) -> AppResult<Option<UpdateInfo>> {
    check_for_updates_internal(&app, true).await
}

#[tauri::command]
pub async fn download_and_install_update(app: AppHandle) -> AppResult<()> {
    download_and_install_update_internal(&app).await
}

#[tauri::command]
pub async fn acknowledge_whats_new(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    {
        let mut cfg = state.config.write().await;
        cfg.system.last_seen_version = Some(CURRENT_VERSION.to_string());
        state.storage.save_config(&cfg)?;
    }
    clear_saved_patch_notes(state.storage.base_dir());
    *state.pending_whats_new.write().await = None;
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn get_current_patch_notes(state: State<'_, AppState>) -> AppResult<PatchNotesPayload> {
    Ok(build_current_version_patch_notes(state.storage.base_dir()))
}
