use std::path::PathBuf;
use std::sync::atomic::Ordering;

use chrono::Utc;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;

use crate::error::{AppError, AppResult};
use crate::models::config::{AppConfig, SystemConfig};
use crate::models::events::{
    LogAddedPayload, PausedChangedPayload, EVENT_LOG_ADDED, EVENT_PAUSED_CHANGED,
};
use crate::models::state::{AppSnapshot, AppState, LogCategory, LogEntry, MemoryMetrics};
use crate::system::metrics::current_process_memory;
use crate::system::notifications::{send_clickable_url_toast, send_giveaway_toast};
use crate::system::tray::{emit_if_window_open, refresh_tray_state, MAIN_WINDOW_LABEL};

#[tauri::command]
pub async fn get_full_snapshot(state: State<'_, AppState>) -> AppResult<AppSnapshot> {
    let config = state.config.read().await.clone();
    let auth = state.auth.read().await.clone();
    let channels_runtime = state.channels_runtime.read().await.clone();
    let drops = state.drops.read().await.clone();
    let claimed_drops_history = state.cache.read().await.claimed_drops_history.clone();
    let stats = state.stats.read().await.clone();
    let logs: Vec<LogEntry> = state.logs.read().await.iter().cloned().collect();
    let paused = state.paused.load(Ordering::Relaxed);
    let hermes_connected = state.hermes_connected.load(Ordering::Relaxed);
    let irc_connected = state.irc_connected.load(Ordering::Relaxed);
    let webview_reopen_count = state.webview_reopen_count.load(Ordering::Relaxed);
    let memory = current_process_memory();

    Ok(AppSnapshot {
        config,
        paused,
        auth,
        hermes_connected,
        irc_connected,
        channels_runtime,
        drops,
        claimed_drops_history,
        stats,
        logs,
        memory,
        webview_reopen_count,
    })
}

#[tauri::command]
pub async fn get_memory_metrics() -> AppResult<MemoryMetrics> {
    Ok(current_process_memory())
}

#[tauri::command]
pub async fn set_paused(
    app: AppHandle,
    state: State<'_, AppState>,
    paused: bool,
) -> AppResult<bool> {
    state.paused.store(paused, Ordering::Relaxed);
    let watching = if paused { 0 } else { state.watching_count().await };
    let chats = if paused { 0 } else { state.irc_joined_count().await };
    refresh_tray_state(&app, paused, watching, chats)?;

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: None,
        message: if paused {
            "Moteur mis en pause.".to_string()
        } else {
            "Moteur repris.".to_string()
        },
        giveaway_command: None,
        giveaway_auto_sent: None,
    };
    state.push_log(entry.clone()).await;
    state.engine_notify.notify_one();

    emit_if_window_open(&app, EVENT_PAUSED_CHANGED, PausedChangedPayload { paused });
    emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    Ok(paused)
}

#[tauri::command]
pub async fn update_system_config(
    app: AppHandle,
    state: State<'_, AppState>,
    system: SystemConfig,
) -> AppResult<SystemConfig> {
    // Sync Windows autostart registry entry with requested setting
    let autostart = app.autolaunch();
    if system.autostart {
        autostart
            .enable()
            .map_err(|e| AppError::System(format!("Autostart enable failed: {e}")))?;
    } else if autostart.is_enabled().unwrap_or(false) {
        autostart
            .disable()
            .map_err(|e| AppError::System(format!("Autostart disable failed: {e}")))?;
    }

    let mut config = state.config.write().await;
    config.system = system.clone();
    state.storage.save_config(&config)?;
    Ok(system)
}

#[tauri::command]
pub async fn get_autostart_status(app: AppHandle) -> AppResult<bool> {
    app.autolaunch()
        .is_enabled()
        .map_err(|e| AppError::System(e.to_string()))
}

#[tauri::command]
pub async fn send_test_giveaway_notification(
    app: AppHandle,
    state: State<'_, AppState>,
    channel_login: String,
    command: String,
    unique_users: usize,
    auto_sent: bool,
) -> AppResult<()> {
    let clean_channel = channel_login.trim().to_lowercase();
    if clean_channel.is_empty() {
        return Err(AppError::InvalidConfig(
            "Nom de chaîne invalide pour la notification.".to_string(),
        ));
    }

    send_giveaway_toast(&clean_channel, &command, unique_users, auto_sent)?;

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::Giveaways,
        channel_login: Some(clean_channel.clone()),
        message: format!(
            "Notification test envoyée : {command} sur {clean_channel} ({unique_users} utilisateurs)"
        ),
        giveaway_command: Some(command),
        giveaway_auto_sent: Some(auto_sent),
    };
    state.push_log(entry.clone()).await;
    emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    Ok(())
}

/// Runs a full dry-run simulation through the real `GiveawayDetector` sliding window
/// (respecting current threshold, prefix, and blacklist), adds a Giveaway log entry,
/// and triggers the clickable Windows Toast notification without sending any IRC PRIVMSG.
#[tauri::command]
pub async fn simulate_giveaway_detection(
    app: AppHandle,
    state: State<'_, AppState>,
    channel_login: String,
    command: String,
) -> AppResult<String> {
    use std::time::{Duration, Instant};
    use crate::engine::giveaway::GiveawayDetector;

    let clean_channel = channel_login.trim().to_lowercase();
    if clean_channel.is_empty() {
        return Err(AppError::InvalidConfig(
            "Nom de chaîne requis pour la simulation.".to_string(),
        ));
    }

    let g_cfg = state.config.read().await.giveaways.clone();
    let mut detector = GiveawayDetector::new();
    let t0 = Instant::now();
    let count = g_cfg.min_unique_users.max(2);
    let mut triggered = None;

    for idx in 0..count {
        let uid = format!("sim_user_{idx}");
        if let Some(trig) = detector.process_message(
            &clean_channel,
            &uid,
            &command,
            &g_cfg,
            t0 + Duration::from_secs(idx as u64),
        ) {
            triggered = Some(trig);
            break;
        }
    }

    let Some(trig) = triggered else {
        return Ok(format!(
            "Aucune détection déclenchée pour '{command}' (vérifie le préfixe '{}' ou la blacklist).",
            g_cfg.command_prefix
        ));
    };

    if g_cfg.windows_notifications {
        send_giveaway_toast(
            &trig.channel_login,
            &trig.command,
            trig.unique_users,
            g_cfg.auto_send_global,
        )?;
    }

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::Giveaways,
        channel_login: Some(trig.channel_login.clone()),
        message: format!(
            "[Simulation] Giveaway détecté sur {} : {} ({} utilisateurs uniques) — aucun message réel envoyé.",
            trig.channel_login, trig.command, trig.unique_users
        ),
        giveaway_command: Some(trig.command.clone()),
        giveaway_auto_sent: Some(g_cfg.auto_send_global),
    };
    state.push_log(entry.clone()).await;
    emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });

    Ok(format!(
        "Détection simulée réussie : {} ({} utilisateurs uniques) sur {} — Notification Windows envoyée.",
        trig.command, trig.unique_users, trig.channel_login
    ))
}

#[tauri::command]
pub async fn send_test_info_notification(
    title: String,
    body: String,
    url: Option<String>,
) -> AppResult<()> {
    send_clickable_url_toast(&title, &body, url.as_deref(), Some("Ouvrir"))
}

#[tauri::command]
pub async fn close_to_tray_now(app: AppHandle) -> AppResult<()> {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        window
            .close()
            .map_err(|e| AppError::System(e.to_string()))?;
    }
    Ok(())
}

#[tauri::command]
pub async fn export_config_json(
    state: State<'_, AppState>,
    path: String,
) -> AppResult<()> {
    let config = state.config.read().await.clone();
    state
        .storage
        .export_config_to_path(&PathBuf::from(path), &config)
}

#[tauri::command]
pub async fn import_config_json(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> AppResult<AppConfig> {
    let imported = state
        .storage
        .import_config_from_path(&PathBuf::from(path))?;

    // Sync autostart with imported config
    let autostart = app.autolaunch();
    if imported.system.autostart {
        let _ = autostart.enable();
    } else if autostart.is_enabled().unwrap_or(false) {
        let _ = autostart.disable();
    }

    let mut config = state.config.write().await;
    *config = imported.clone();
    state.storage.save_config(&config)?;
    Ok(imported)
}
