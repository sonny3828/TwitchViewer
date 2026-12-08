use std::path::PathBuf;
use std::sync::atomic::Ordering;

use chrono::Utc;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_autostart::ManagerExt;

use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::models::config::{
    AppConfig, ExternalNotificationsConfig, LanguageSetting, SystemConfig, WebUiConfig,
};
use crate::models::events::{
    LogAddedPayload, PausedChangedPayload, EVENT_LOG_ADDED, EVENT_PAUSED_CHANGED,
    EVENT_STATE_CHANGED,
};
use crate::models::state::{AppSnapshot, AppState, LogCategory, LogEntry, MemoryMetrics};
use crate::system::metrics::current_process_memory;
use crate::system::notifications::{send_clickable_url_toast, send_giveaway_toast};
use crate::system::tray::{emit_if_window_open, refresh_tray_state, MAIN_WINDOW_LABEL};

#[tauri::command]
pub async fn get_full_snapshot(state: State<'_, AppState>) -> AppResult<AppSnapshot> {
    let config = state.config.read().await.clone();
    let resolved_language = state.lang();
    let auth = state.auth.read().await.clone();
    let slot_1 = state.slot_1.read().await.clone();
    let slot_2 = state.slot_2.read().await.clone();
    let drops_conflict = *state.drops_conflict.read().await;
    let selected_drops_channel = state.selected_drops_channel.read().await.clone();
    let drops_auto_farm = state.auto_farm.read().await.clone();
    let channels_runtime = state.channels_runtime.read().await.clone();
    let drops = state.drops.read().await.clone();
    let active_campaigns = state.active_campaigns.read().await.clone();
    let claimed_drops_history = state.cache.read().await.claimed_drops_history.clone();
    let stats = state.stats.read().await.clone();
    let logs: Vec<LogEntry> = state.logs.read().await.iter().cloned().collect();
    let paused = state.paused.load(Ordering::Relaxed);
    let hermes_connected = state.hermes_connected.load(Ordering::Relaxed);
    let irc_connected = state.irc_connected.load(Ordering::Relaxed);
    let webview_reopen_count = state.webview_reopen_count.load(Ordering::Relaxed);
    let memory = current_process_memory();
    let radar_summary = state.radar_summary().await;

    Ok(AppSnapshot {
        config,
        resolved_language,
        paused,
        auth,
        hermes_connected,
        irc_connected,
        slot_1,
        slot_2,
        drops_conflict,
        selected_drops_channel,
        drops_auto_farm,
        channels_runtime,
        drops,
        active_campaigns,
        claimed_drops_history,
        stats,
        logs,
        memory,
        webview_reopen_count,
        radar_summary,
    })
}

#[tauri::command]
pub async fn get_logs(state: State<'_, AppState>) -> AppResult<Vec<LogEntry>> {
    Ok(state.logs.read().await.iter().cloned().collect())
}

#[tauri::command]
pub async fn get_memory_metrics() -> AppResult<MemoryMetrics> {
    Ok(current_process_memory())
}

#[tauri::command]
pub async fn set_language(
    app: AppHandle,
    state: State<'_, AppState>,
    language: LanguageSetting,
) -> AppResult<Lang> {
    let resolved = Lang::resolve(language);
    state.set_resolved_lang(resolved);

    {
        let mut config = state.config.write().await;
        config.system.language = language;
        state.storage.save_config(&config)?;
    }

    let paused = state.paused.load(Ordering::Relaxed);
    let watching = if paused { 0 } else { state.watching_count().await };
    let chats = if paused { 0 } else { state.irc_joined_count().await };
    refresh_tray_state(&app, resolved, paused, watching, chats)?;

    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(resolved)
}

#[tauri::command]
pub async fn set_paused(
    app: AppHandle,
    state: State<'_, AppState>,
    paused: bool,
) -> AppResult<bool> {
    let lang = state.lang();
    state.paused.store(paused, Ordering::Relaxed);
    let watching = if paused { 0 } else { state.watching_count().await };
    let chats = if paused { 0 } else { state.irc_joined_count().await };
    refresh_tray_state(&app, lang, paused, watching, chats)?;

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: None,
        message: i18n::log_paused_from_ui(lang, paused),
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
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

    let resolved = Lang::resolve(system.language);
    state.set_resolved_lang(resolved);

    let prev_debug = state.is_debug_mode();
    let saved_system = {
        let mut config = state.config.write().await;
        let prev_seen = config.system.last_seen_version.clone();
        config.system = system;
        if config.system.last_seen_version.is_none() {
            config.system.last_seen_version = prev_seen;
        }
        state.storage.save_config(&config)?;
        config.system.clone()
    };

    state.set_debug_mode(saved_system.debug_mode);
    if saved_system.debug_mode != prev_debug {
        let toggle_entry = LogEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            category: LogCategory::System,
            channel_login: None,
            message: i18n::log_debug_mode_toggled(resolved, saved_system.debug_mode),
            giveaway_command: None,
            giveaway_auto_sent: None,
            is_debug: false,
        };
        if state.push_log(toggle_entry.clone()).await {
            emit_if_window_open(
                &app,
                EVENT_LOG_ADDED,
                LogAddedPayload {
                    entry: toggle_entry,
                },
            );
        }

        if saved_system.debug_mode {
            // Reset one-shot diagnostic caches so active subsystems immediately emit fresh
            // diagnostics on their next tick without requiring an app restart.
            state.spade_confirmed_broadcasts.write().await.clear();
            *state.last_drops_sync_diag.write().await = None;
            state.last_drops_session_diag.write().await.clear();
            state.irc_keepalive_logged.store(false, Ordering::Relaxed);
            state.irc_chatters_verified_channels.write().await.clear();
            for hls_sess in state.hls_sessions.write().await.values_mut() {
                hls_sess.confirmed_logged = false;
            }
            if let Some(sess) = state.session.read().await.clone() {
                let app_clone = app.clone();
                tokio::spawn(async move {
                    crate::commands::auth::log_oauth_validation_diagnostic(&app_clone, &sess).await;
                });
            }
        }
    }

    let paused = state.paused.load(Ordering::Relaxed);
    let watching = if paused { 0 } else { state.watching_count().await };
    let chats = if paused { 0 } else { state.irc_joined_count().await };
    refresh_tray_state(&app, resolved, paused, watching, chats)?;
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());

    Ok(saved_system)
}

#[tauri::command]
pub async fn update_external_notifications_config(
    app: AppHandle,
    state: State<'_, AppState>,
    mut config: ExternalNotificationsConfig,
) -> AppResult<ExternalNotificationsConfig> {
    config.ntfy_server_url = config.ntfy_server_url.trim().to_string();
    if config.ntfy_server_url.is_empty() {
        config.ntfy_server_url = "https://ntfy.sh".to_string();
    }
    config.ntfy_topic = config.ntfy_topic.trim().to_string();
    config.ntfy_token = config
        .ntfy_token
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    config.discord_webhook_url = config.discord_webhook_url.trim().to_string();

    {
        let mut app_cfg = state.config.write().await;
        app_cfg.external_notifications = config.clone();
        state.storage.save_config(&app_cfg)?;
    }

    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(config)
}

#[tauri::command]
pub async fn test_external_notifications(
    state: State<'_, AppState>,
    mut config: ExternalNotificationsConfig,
) -> AppResult<String> {
    config.ntfy_server_url = config.ntfy_server_url.trim().to_string();
    if config.ntfy_server_url.is_empty() {
        config.ntfy_server_url = "https://ntfy.sh".to_string();
    }
    config.ntfy_topic = config.ntfy_topic.trim().to_string();
    config.ntfy_token = config
        .ntfy_token
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());
    config.discord_webhook_url = config.discord_webhook_url.trim().to_string();

    let lang = state.lang();
    crate::push_notify::send_push_to_enabled_targets(
        &state.http,
        &config,
        lang,
        &crate::push_notify::PushNotificationEvent::Test,
    )
    .await
}

#[tauri::command]
pub async fn update_web_ui_config(
    app: AppHandle,
    state: State<'_, AppState>,
    mut config: WebUiConfig,
) -> AppResult<WebUiConfig> {
    config.web_ui_bind = config.web_ui_bind.trim().to_string();
    if config.web_ui_bind.is_empty() {
        config.web_ui_bind = "127.0.0.1".to_string();
    }
    if config.web_ui_port == 0 {
        config.web_ui_port = 8787;
    }
    config.web_ui_password = config.web_ui_password.trim().to_string();
    if config.web_ui_enabled && config.web_ui_password.is_empty() {
        config.web_ui_password = crate::web_ui::generate_web_ui_password();
    }

    {
        let mut app_cfg = state.config.write().await;
        app_cfg.web_ui = config.clone();
        state.storage.save_config(&app_cfg)?;
    }

    crate::web_ui::sync_web_ui_server(&app).await;

    let final_cfg = state.config.read().await.web_ui.clone();
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(final_cfg)
}

#[tauri::command]
pub async fn regenerate_web_ui_password(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<WebUiConfig> {
    let new_pwd = crate::web_ui::generate_web_ui_password();
    let updated = {
        let mut app_cfg = state.config.write().await;
        app_cfg.web_ui.web_ui_password = new_pwd;
        state.storage.save_config(&app_cfg)?;
        app_cfg.web_ui.clone()
    };

    crate::web_ui::sync_web_ui_server(&app).await;
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(updated)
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
    let lang = state.lang();
    let clean_channel = channel_login.trim().to_lowercase();
    if clean_channel.is_empty() {
        return Err(AppError::InvalidConfig(i18n::err_invalid_channel_name(lang)));
    }

    send_giveaway_toast(lang, &clean_channel, &command, unique_users, auto_sent)?;

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::Giveaways,
        channel_login: Some(clean_channel.clone()),
        message: i18n::log_test_toast(lang, &clean_channel, &command, unique_users),
        giveaway_command: Some(command),
        giveaway_auto_sent: Some(auto_sent),
        is_debug: false,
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

    let lang = state.lang();
    let clean_channel = channel_login.trim().to_lowercase();
    if clean_channel.is_empty() {
        return Err(AppError::InvalidConfig(i18n::err_invalid_channel_name(lang)));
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
        return Ok(i18n::sim_no_trigger(lang, &command, &g_cfg.command_prefix));
    };

    if g_cfg.windows_notifications {
        send_giveaway_toast(
            lang,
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
        message: i18n::log_giveaway_sim_entry(
            lang,
            &trig.channel_login,
            &trig.command,
            trig.unique_users,
        ),
        giveaway_command: Some(trig.command.clone()),
        giveaway_auto_sent: Some(g_cfg.auto_send_global),
        is_debug: false,
    };
    state.push_log(entry.clone()).await;
    emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });

    Ok(i18n::sim_triggered_ok(
        lang,
        &trig.command,
        trig.unique_users,
        &trig.channel_login,
    ))
}

#[tauri::command]
pub async fn send_test_info_notification(
    state: State<'_, AppState>,
    title: String,
    body: String,
    url: Option<String>,
) -> AppResult<()> {
    let lang = state.lang();
    send_clickable_url_toast(
        &title,
        &body,
        url.as_deref(),
        Some(i18n::toast_open_generic(lang)),
    )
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
    let mut imported = state
        .storage
        .import_config_from_path(&PathBuf::from(path))?;
    for ch in &mut imported.channels {
        ch.normalize_legacy();
    }

    let autostart = app.autolaunch();
    if imported.system.autostart {
        let _ = autostart.enable();
    } else if autostart.is_enabled().unwrap_or(false) {
        let _ = autostart.disable();
    }

    let resolved = Lang::resolve(imported.system.language);
    state.set_resolved_lang(resolved);
    state.set_debug_mode(imported.system.debug_mode);

    {
        let mut config = state.config.write().await;
        *config = imported.clone();
        state.storage.save_config(&config)?;
    }

    let paused = state.paused.load(Ordering::Relaxed);
    let watching = if paused { 0 } else { state.watching_count().await };
    let chats = if paused { 0 } else { state.irc_joined_count().await };
    let _ = refresh_tray_state(&app, resolved, paused, watching, chats);
    crate::web_ui::sync_web_ui_server(&app).await;
    state.engine_notify.notify_one();
    state.radar_notify.notify_one();
    emit_if_window_open(&app, crate::models::events::EVENT_RADAR_UPDATED, ());
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(imported)
}
