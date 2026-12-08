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
use crate::runtime::RuntimeContext;
use crate::system::metrics::current_process_memory;
use crate::system::notifications::{send_clickable_url_toast, send_giveaway_toast};
use crate::system::tray::MAIN_WINDOW_LABEL;

pub(crate) async fn get_full_snapshot_core(ctx: &RuntimeContext) -> AppResult<AppSnapshot> {
    let state = ctx.state();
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
        platform: std::env::consts::OS.to_string(),
        is_headless: matches!(ctx, RuntimeContext::Headless(_)),
    })
}

#[tauri::command]
pub async fn get_full_snapshot(app: AppHandle) -> AppResult<AppSnapshot> {
    get_full_snapshot_core(&RuntimeContext::from_app(&app)).await
}

pub(crate) async fn get_logs_core(ctx: &RuntimeContext) -> AppResult<Vec<LogEntry>> {
    Ok(ctx.state().logs.read().await.iter().cloned().collect())
}

#[tauri::command]
pub async fn get_logs(state: State<'_, AppState>) -> AppResult<Vec<LogEntry>> {
    Ok(state.logs.read().await.iter().cloned().collect())
}

pub(crate) async fn get_memory_metrics_core() -> AppResult<MemoryMetrics> {
    Ok(current_process_memory())
}

#[tauri::command]
pub async fn get_memory_metrics() -> AppResult<MemoryMetrics> {
    get_memory_metrics_core().await
}

pub(crate) async fn set_language_core(
    ctx: &RuntimeContext,
    language: LanguageSetting,
) -> AppResult<Lang> {
    let state = ctx.state();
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
    let _ = ctx.refresh_tray_state(resolved, paused, watching, chats);

    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(resolved)
}

#[tauri::command]
pub async fn set_language(
    app: AppHandle,
    _state: State<'_, AppState>,
    language: LanguageSetting,
) -> AppResult<Lang> {
    set_language_core(&RuntimeContext::from_app(&app), language).await
}

pub(crate) async fn set_paused_core(ctx: &RuntimeContext, paused: bool) -> AppResult<bool> {
    let state = ctx.state();
    let lang = state.lang();
    state.paused.store(paused, Ordering::Relaxed);
    let watching = if paused { 0 } else { state.watching_count().await };
    let chats = if paused { 0 } else { state.irc_joined_count().await };
    let _ = ctx.refresh_tray_state(lang, paused, watching, chats);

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

    ctx.emit_if_window_open(EVENT_PAUSED_CHANGED, PausedChangedPayload { paused });
    ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(paused)
}

#[tauri::command]
pub async fn set_paused(
    app: AppHandle,
    _state: State<'_, AppState>,
    paused: bool,
) -> AppResult<bool> {
    set_paused_core(&RuntimeContext::from_app(&app), paused).await
}

pub(crate) async fn update_system_config_core(
    ctx: &RuntimeContext,
    system: SystemConfig,
) -> AppResult<SystemConfig> {
    if let RuntimeContext::Desktop(app) = ctx {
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
    }

    let state = ctx.state();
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
            ctx.emit_if_window_open(
                EVENT_LOG_ADDED,
                LogAddedPayload {
                    entry: toggle_entry,
                },
            );
        }

        if saved_system.debug_mode {
            state.spade_confirmed_broadcasts.write().await.clear();
            *state.last_drops_sync_diag.write().await = None;
            state.last_drops_session_diag.write().await.clear();
            state.irc_keepalive_logged.store(false, Ordering::Relaxed);
            state.irc_chatters_verified_channels.write().await.clear();
            for hls_sess in state.hls_sessions.write().await.values_mut() {
                hls_sess.confirmed_logged = false;
            }
            if let Some(sess) = state.session.read().await.clone() {
                let ctx_clone = ctx.clone();
                tokio::spawn(async move {
                    crate::commands::auth::log_oauth_validation_diagnostic(&ctx_clone, &sess).await;
                });
            }
        }
    }

    let paused = state.paused.load(Ordering::Relaxed);
    let watching = if paused { 0 } else { state.watching_count().await };
    let chats = if paused { 0 } else { state.irc_joined_count().await };
    let _ = ctx.refresh_tray_state(resolved, paused, watching, chats);
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());

    Ok(saved_system)
}

#[tauri::command]
pub async fn update_system_config(
    app: AppHandle,
    _state: State<'_, AppState>,
    system: SystemConfig,
) -> AppResult<SystemConfig> {
    update_system_config_core(&RuntimeContext::from_app(&app), system).await
}

pub(crate) async fn update_external_notifications_config_core(
    ctx: &RuntimeContext,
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

    let state = ctx.state();
    {
        let mut app_cfg = state.config.write().await;
        app_cfg.external_notifications = config.clone();
        state.storage.save_config(&app_cfg)?;
    }

    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(config)
}

#[tauri::command]
pub async fn update_external_notifications_config(
    app: AppHandle,
    _state: State<'_, AppState>,
    config: ExternalNotificationsConfig,
) -> AppResult<ExternalNotificationsConfig> {
    update_external_notifications_config_core(&RuntimeContext::from_app(&app), config).await
}

pub(crate) async fn test_external_notifications_core(
    ctx: &RuntimeContext,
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

    let state = ctx.state();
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
pub async fn test_external_notifications(
    app: AppHandle,
    config: ExternalNotificationsConfig,
) -> AppResult<String> {
    test_external_notifications_core(&RuntimeContext::from_app(&app), config).await
}

pub(crate) async fn update_web_ui_config_core(
    ctx: &RuntimeContext,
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

    let state = ctx.state();
    {
        let mut app_cfg = state.config.write().await;
        app_cfg.web_ui = config.clone();
        state.storage.save_config(&app_cfg)?;
    }

    crate::web_ui::sync_web_ui_server(ctx).await;

    let final_cfg = state.config.read().await.web_ui.clone();
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(final_cfg)
}

#[tauri::command]
pub async fn update_web_ui_config(
    app: AppHandle,
    _state: State<'_, AppState>,
    config: WebUiConfig,
) -> AppResult<WebUiConfig> {
    update_web_ui_config_core(&RuntimeContext::from_app(&app), config).await
}

pub(crate) async fn regenerate_web_ui_password_core(
    ctx: &RuntimeContext,
) -> AppResult<WebUiConfig> {
    let state = ctx.state();
    let new_pwd = crate::web_ui::generate_web_ui_password();
    let updated = {
        let mut app_cfg = state.config.write().await;
        app_cfg.web_ui.web_ui_password = new_pwd;
        state.storage.save_config(&app_cfg)?;
        app_cfg.web_ui.clone()
    };

    crate::web_ui::sync_web_ui_server(ctx).await;
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(updated)
}

#[tauri::command]
pub async fn regenerate_web_ui_password(
    app: AppHandle,
    _state: State<'_, AppState>,
) -> AppResult<WebUiConfig> {
    regenerate_web_ui_password_core(&RuntimeContext::from_app(&app)).await
}

pub(crate) async fn get_autostart_status_core(ctx: &RuntimeContext) -> AppResult<bool> {
    match ctx {
        RuntimeContext::Desktop(app) => app
            .autolaunch()
            .is_enabled()
            .map_err(|e| AppError::System(e.to_string())),
        RuntimeContext::Headless(_) => Ok(false),
    }
}

#[tauri::command]
pub async fn get_autostart_status(app: AppHandle) -> AppResult<bool> {
    get_autostart_status_core(&RuntimeContext::from_app(&app)).await
}

pub(crate) async fn send_test_giveaway_notification_core(
    ctx: &RuntimeContext,
    channel_login: String,
    command: String,
    unique_users: usize,
    auto_sent: bool,
) -> AppResult<()> {
    let state = ctx.state();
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
    ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
    Ok(())
}

#[tauri::command]
pub async fn send_test_giveaway_notification(
    app: AppHandle,
    _state: State<'_, AppState>,
    channel_login: String,
    command: String,
    unique_users: usize,
    auto_sent: bool,
) -> AppResult<()> {
    send_test_giveaway_notification_core(
        &RuntimeContext::from_app(&app),
        channel_login,
        command,
        unique_users,
        auto_sent,
    )
    .await
}

pub(crate) async fn simulate_giveaway_detection_core(
    ctx: &RuntimeContext,
    channel_login: String,
    command: String,
) -> AppResult<String> {
    use std::time::{Duration, Instant};
    use crate::engine::giveaway::GiveawayDetector;

    let state = ctx.state();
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
        let _ = send_giveaway_toast(
            lang,
            &trig.channel_login,
            &trig.command,
            trig.unique_users,
            g_cfg.auto_send_global,
        );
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
    ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });

    Ok(i18n::sim_triggered_ok(
        lang,
        &trig.command,
        trig.unique_users,
        &trig.channel_login,
    ))
}

#[tauri::command]
pub async fn simulate_giveaway_detection(
    app: AppHandle,
    _state: State<'_, AppState>,
    channel_login: String,
    command: String,
) -> AppResult<String> {
    simulate_giveaway_detection_core(&RuntimeContext::from_app(&app), channel_login, command).await
}

pub(crate) async fn send_test_info_notification_core(
    ctx: &RuntimeContext,
    title: String,
    body: String,
    url: Option<String>,
) -> AppResult<()> {
    let lang = ctx.state().lang();
    send_clickable_url_toast(
        &title,
        &body,
        url.as_deref(),
        Some(i18n::toast_open_generic(lang)),
    )
}

#[tauri::command]
pub async fn send_test_info_notification(
    app: AppHandle,
    title: String,
    body: String,
    url: Option<String>,
) -> AppResult<()> {
    send_test_info_notification_core(&RuntimeContext::from_app(&app), title, body, url).await
}

pub(crate) async fn close_to_tray_now_core(ctx: &RuntimeContext) -> AppResult<()> {
    if let RuntimeContext::Desktop(app) = ctx {
        if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
            window
                .close()
                .map_err(|e| AppError::System(e.to_string()))?;
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn close_to_tray_now(app: AppHandle) -> AppResult<()> {
    close_to_tray_now_core(&RuntimeContext::from_app(&app)).await
}

pub(crate) async fn export_config_json_core(ctx: &RuntimeContext, path: String) -> AppResult<()> {
    let state = ctx.state();
    let config = state.config.read().await.clone();
    state
        .storage
        .export_config_to_path(&PathBuf::from(path), &config)
}

#[tauri::command]
pub async fn export_config_json(
    app: AppHandle,
    path: String,
) -> AppResult<()> {
    export_config_json_core(&RuntimeContext::from_app(&app), path).await
}

/// Returns the pretty-printed `config.json` text (browser Web UI download export).
pub(crate) async fn export_config_json_string_core(ctx: &RuntimeContext) -> AppResult<String> {
    let config = ctx.state().config.read().await.clone();
    Ok(serde_json::to_string_pretty(&config)?)
}

async fn apply_imported_config(ctx: &RuntimeContext, mut imported: AppConfig) -> AppResult<AppConfig> {
    for ch in &mut imported.channels {
        ch.normalize_legacy();
    }

    if let RuntimeContext::Desktop(app) = ctx {
        let autostart = app.autolaunch();
        if imported.system.autostart {
            let _ = autostart.enable();
        } else if autostart.is_enabled().unwrap_or(false) {
            let _ = autostart.disable();
        }
    }

    let state = ctx.state();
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
    let _ = ctx.refresh_tray_state(resolved, paused, watching, chats);
    crate::web_ui::sync_web_ui_server(ctx).await;
    state.engine_notify.notify_one();
    state.radar_notify.notify_one();
    ctx.emit_if_window_open(crate::models::events::EVENT_RADAR_UPDATED, ());
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(imported)
}

pub(crate) async fn import_config_json_core(
    ctx: &RuntimeContext,
    path: String,
) -> AppResult<AppConfig> {
    let imported = ctx
        .state()
        .storage
        .import_config_from_path(&PathBuf::from(path))?;
    apply_imported_config(ctx, imported).await
}

/// Imports a JSON configuration directly from raw text (browser Web UI file upload import).
pub(crate) async fn import_config_json_string_core(
    ctx: &RuntimeContext,
    raw_json: String,
) -> AppResult<AppConfig> {
    let imported: AppConfig = serde_json::from_str(&raw_json)?;
    apply_imported_config(ctx, imported).await
}

#[tauri::command]
pub async fn import_config_json(
    app: AppHandle,
    _state: State<'_, AppState>,
    path: String,
) -> AppResult<AppConfig> {
    import_config_json_core(&RuntimeContext::from_app(&app), path).await
}
