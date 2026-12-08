use std::sync::atomic::Ordering;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use crate::error::{AppError, AppResult};
use crate::i18n;
use crate::models::config::{RadarCategoryConfig, RadarChannelConfig};
use crate::models::events::{
    LogAddedPayload, EVENT_LOG_ADDED, EVENT_RADAR_UPDATED, EVENT_STATE_CHANGED,
};
use crate::models::state::{AppState, LogCategory, LogEntry, RadarSnapshot};
use crate::radar::parser::{infer_tag_from_filename, parse_channel_list_text};
use crate::runtime::RuntimeContext;
use crate::twitch::gql::TwitchCategorySuggestion;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadarImportResult {
    pub added: usize,
    pub tagged: usize,
    pub skipped: usize,
    pub total_channels: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadTextFileResult {
    pub content: String,
    pub suggested_tag: String,
}

pub(crate) async fn get_radar_snapshot_core(ctx: &RuntimeContext) -> AppResult<RadarSnapshot> {
    let state = ctx.state();
    let config = state.config.read().await.radar.clone();
    let active_sockets = state.radar_active_sockets.load(Ordering::Relaxed);
    let live_channels = state.radar_live_channels.read().await.clone();
    let listening_count = live_channels.values().filter(|c| c.joined_irc).count();
    let category_runtime = state.radar_category_runtime.read().await.clone();
    let alerts = state.radar_alerts.read().await.iter().cloned().collect();
    let last_list_scan_at = *state.radar_last_list_scan_at.read().await;
    let last_category_scan_at = *state.radar_last_category_scan_at.read().await;

    Ok(RadarSnapshot {
        config,
        active_sockets,
        listening_count,
        live_channels,
        category_runtime,
        alerts,
        last_list_scan_at,
        last_category_scan_at,
    })
}

#[tauri::command]
pub async fn get_radar_snapshot(app: AppHandle) -> AppResult<RadarSnapshot> {
    get_radar_snapshot_core(&RuntimeContext::from_app(&app)).await
}

pub(crate) async fn set_radar_enabled_core(
    ctx: &RuntimeContext,
    enabled: bool,
) -> AppResult<bool> {
    let state = ctx.state();
    {
        let mut cfg = state.config.write().await;
        cfg.radar.enabled = enabled;
        state.storage.save_config(&cfg)?;
    }
    let lang = state.lang();
    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: None,
        message: i18n::log_radar_toggled(lang, enabled),
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
    };
    state.push_log(entry.clone()).await;
    state.radar_notify.notify_one();

    ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
    ctx.emit_if_window_open(EVENT_RADAR_UPDATED, ());
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(enabled)
}

#[tauri::command]
pub async fn set_radar_enabled(
    app: AppHandle,
    _state: State<'_, AppState>,
    enabled: bool,
) -> AppResult<bool> {
    set_radar_enabled_core(&RuntimeContext::from_app(&app), enabled).await
}

pub(crate) async fn update_radar_settings_core(
    ctx: &RuntimeContext,
    max_online_channels: usize,
    windows_notifications: bool,
) -> AppResult<()> {
    let state = ctx.state();
    {
        let mut cfg = state.config.write().await;
        cfg.radar.max_online_channels = max_online_channels.clamp(10, 300);
        cfg.radar.windows_notifications = windows_notifications;
        state.storage.save_config(&cfg)?;
    }
    state.radar_notify.notify_one();
    ctx.emit_if_window_open(EVENT_RADAR_UPDATED, ());
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn update_radar_settings(
    app: AppHandle,
    _state: State<'_, AppState>,
    max_online_channels: usize,
    windows_notifications: bool,
) -> AppResult<()> {
    update_radar_settings_core(
        &RuntimeContext::from_app(&app),
        max_online_channels,
        windows_notifications,
    )
    .await
}

pub(crate) async fn read_radar_text_file_core(
    ctx: &RuntimeContext,
    path: String,
) -> AppResult<ReadTextFileResult> {
    let lang = ctx.state().lang();
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidConfig(i18n::err_radar_file_read(lang)));
    }
    let content = std::fs::read_to_string(trimmed)
        .map_err(|e| AppError::InvalidConfig(format!("{}: {e}", i18n::err_radar_file_read(lang))))?;
    let suggested_tag = infer_tag_from_filename(trimmed);
    Ok(ReadTextFileResult {
        content,
        suggested_tag,
    })
}

#[tauri::command]
pub async fn read_radar_text_file(
    app: AppHandle,
    path: String,
) -> AppResult<ReadTextFileResult> {
    read_radar_text_file_core(&RuntimeContext::from_app(&app), path).await
}

pub(crate) async fn import_radar_channels_core(
    ctx: &RuntimeContext,
    raw_text: String,
    tag: Option<String>,
) -> AppResult<RadarImportResult> {
    let state = ctx.state();
    let parsed = parse_channel_list_text(&raw_text);
    let clean_tag = tag
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty());

    let mut added = 0usize;
    let mut tagged = 0usize;
    let total_channels;

    {
        let mut cfg = state.config.write().await;
        for login in parsed.logins {
            if let Some(existing) = cfg
                .radar
                .channels
                .iter_mut()
                .find(|c| c.login.eq_ignore_ascii_case(&login))
            {
                if let Some(ref t) = clean_tag {
                    if !existing.tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                        existing.tags.push(t.clone());
                        tagged += 1;
                    }
                }
            } else {
                let mut tags = Vec::new();
                if let Some(ref t) = clean_tag {
                    tags.push(t.clone());
                }
                cfg.radar.channels.push(RadarChannelConfig {
                    login,
                    tags,
                    enabled: true,
                });
                added += 1;
            }
        }
        total_channels = cfg.radar.channels.len();
        state.storage.save_config(&cfg)?;
    }

    let lang = state.lang();
    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: None,
        message: i18n::log_radar_imported(
            lang,
            added,
            tagged,
            parsed.skipped,
            clean_tag.as_deref(),
        ),
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
    };
    state.push_log(entry.clone()).await;
    state.radar_notify.notify_one();

    ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
    ctx.emit_if_window_open(EVENT_RADAR_UPDATED, ());
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());

    Ok(RadarImportResult {
        added,
        tagged,
        skipped: parsed.skipped,
        total_channels,
    })
}

#[tauri::command]
pub async fn import_radar_channels(
    app: AppHandle,
    _state: State<'_, AppState>,
    raw_text: String,
    tag: Option<String>,
) -> AppResult<RadarImportResult> {
    import_radar_channels_core(&RuntimeContext::from_app(&app), raw_text, tag).await
}

pub(crate) async fn toggle_radar_channel_core(
    ctx: &RuntimeContext,
    login: String,
    enabled: bool,
) -> AppResult<()> {
    let state = ctx.state();
    {
        let mut cfg = state.config.write().await;
        if let Some(ch) = cfg
            .radar
            .channels
            .iter_mut()
            .find(|c| c.login.eq_ignore_ascii_case(&login))
        {
            ch.enabled = enabled;
        }
        state.storage.save_config(&cfg)?;
    }
    state.radar_notify.notify_one();
    ctx.emit_if_window_open(EVENT_RADAR_UPDATED, ());
    Ok(())
}

#[tauri::command]
pub async fn toggle_radar_channel(
    app: AppHandle,
    _state: State<'_, AppState>,
    login: String,
    enabled: bool,
) -> AppResult<()> {
    toggle_radar_channel_core(&RuntimeContext::from_app(&app), login, enabled).await
}

pub(crate) async fn remove_radar_channel_core(
    ctx: &RuntimeContext,
    login: String,
) -> AppResult<()> {
    let state = ctx.state();
    {
        let mut cfg = state.config.write().await;
        cfg.radar
            .channels
            .retain(|c| !c.login.eq_ignore_ascii_case(&login));
        state.storage.save_config(&cfg)?;
    }
    state.radar_notify.notify_one();
    ctx.emit_if_window_open(EVENT_RADAR_UPDATED, ());
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn remove_radar_channel(
    app: AppHandle,
    _state: State<'_, AppState>,
    login: String,
) -> AppResult<()> {
    remove_radar_channel_core(&RuntimeContext::from_app(&app), login).await
}

pub(crate) async fn bulk_radar_tag_action_core(
    ctx: &RuntimeContext,
    tag: String,
    action: String,
    new_tag: Option<String>,
) -> AppResult<usize> {
    let state = ctx.state();
    let target_tag = tag.trim().to_string();
    let is_all = target_tag.is_empty() || target_tag == "__all__";
    let mut affected = 0usize;

    {
        let mut cfg = state.config.write().await;
        match action.as_str() {
            "enable_all" => {
                for ch in &mut cfg.radar.channels {
                    if is_all || ch.tags.iter().any(|t| t.eq_ignore_ascii_case(&target_tag)) {
                        if !ch.enabled {
                            ch.enabled = true;
                            affected += 1;
                        }
                    }
                }
            }
            "disable_all" => {
                for ch in &mut cfg.radar.channels {
                    if is_all || ch.tags.iter().any(|t| t.eq_ignore_ascii_case(&target_tag)) {
                        if ch.enabled {
                            ch.enabled = false;
                            affected += 1;
                        }
                    }
                }
            }
            "rename_tag" => {
                let renamed = new_tag.unwrap_or_default().trim().to_string();
                if !is_all && !renamed.is_empty() {
                    for ch in &mut cfg.radar.channels {
                        let had = ch.tags.iter().any(|t| t.eq_ignore_ascii_case(&target_tag));
                        if had {
                            ch.tags.retain(|t| !t.eq_ignore_ascii_case(&target_tag));
                            if !ch.tags.iter().any(|t| t.eq_ignore_ascii_case(&renamed)) {
                                ch.tags.push(renamed.clone());
                            }
                            affected += 1;
                        }
                    }
                }
            }
            "delete_tag_only" => {
                if !is_all {
                    for ch in &mut cfg.radar.channels {
                        let before = ch.tags.len();
                        ch.tags.retain(|t| !t.eq_ignore_ascii_case(&target_tag));
                        if ch.tags.len() != before {
                            affected += 1;
                        }
                    }
                }
            }
            "delete_channels" => {
                let before = cfg.radar.channels.len();
                if is_all {
                    cfg.radar.channels.clear();
                } else {
                    cfg.radar
                        .channels
                        .retain(|ch| !ch.tags.iter().any(|t| t.eq_ignore_ascii_case(&target_tag)));
                }
                affected = before.saturating_sub(cfg.radar.channels.len());
            }
            _ => {
                return Err(AppError::InvalidConfig(format!("Unknown bulk action: {action}")));
            }
        }
        state.storage.save_config(&cfg)?;
    }

    state.radar_notify.notify_one();
    ctx.emit_if_window_open(EVENT_RADAR_UPDATED, ());
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(affected)
}

#[tauri::command]
pub async fn bulk_radar_tag_action(
    app: AppHandle,
    _state: State<'_, AppState>,
    tag: String,
    action: String,
    new_tag: Option<String>,
) -> AppResult<usize> {
    bulk_radar_tag_action_core(&RuntimeContext::from_app(&app), tag, action, new_tag).await
}

pub(crate) async fn search_radar_categories_core(
    ctx: &RuntimeContext,
    query: String,
) -> AppResult<Vec<TwitchCategorySuggestion>> {
    ctx.state().gql.search_twitch_categories(&query).await
}

#[tauri::command]
pub async fn search_radar_categories(
    state: State<'_, AppState>,
    query: String,
) -> AppResult<Vec<TwitchCategorySuggestion>> {
    state.gql.search_twitch_categories(&query).await
}

pub(crate) async fn upsert_radar_category_core(
    ctx: &RuntimeContext,
    mut category: RadarCategoryConfig,
) -> AppResult<RadarCategoryConfig> {
    let state = ctx.state();
    let lang = state.lang();
    category.name = category.name.trim().to_string();
    if category.name.is_empty() {
        return Err(AppError::InvalidConfig(i18n::err_radar_empty_category(lang)));
    }
    if category.display_name.trim().is_empty() {
        category.display_name = category.name.clone();
    }
    if category.id.trim().is_empty() {
        category.id = uuid::Uuid::new_v4().to_string();
    }
    category.max_channels = category.max_channels.clamp(1, 150);
    category.languages = category
        .languages
        .into_iter()
        .map(|l| l.trim().to_uppercase())
        .filter(|l| !l.is_empty())
        .collect();
    category.title_keywords = category
        .title_keywords
        .into_iter()
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
        .collect();

    {
        let mut cfg = state.config.write().await;
        if let Some(existing) = cfg
            .radar
            .categories
            .iter_mut()
            .find(|c| c.id == category.id || c.name.eq_ignore_ascii_case(&category.name))
        {
            category.id = existing.id.clone();
            *existing = category.clone();
        } else {
            cfg.radar.categories.push(category.clone());
        }
        state.storage.save_config(&cfg)?;
    }

    state.radar_notify.notify_one();
    ctx.emit_if_window_open(EVENT_RADAR_UPDATED, ());
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(category)
}

#[tauri::command]
pub async fn upsert_radar_category(
    app: AppHandle,
    _state: State<'_, AppState>,
    category: RadarCategoryConfig,
) -> AppResult<RadarCategoryConfig> {
    upsert_radar_category_core(&RuntimeContext::from_app(&app), category).await
}

pub(crate) async fn remove_radar_category_core(
    ctx: &RuntimeContext,
    category_id: String,
) -> AppResult<()> {
    let state = ctx.state();
    {
        let mut cfg = state.config.write().await;
        cfg.radar.categories.retain(|c| c.id != category_id);
        state.storage.save_config(&cfg)?;
    }
    state
        .radar_category_runtime
        .write()
        .await
        .remove(&category_id);
    state.radar_notify.notify_one();
    ctx.emit_if_window_open(EVENT_RADAR_UPDATED, ());
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn remove_radar_category(
    app: AppHandle,
    _state: State<'_, AppState>,
    category_id: String,
) -> AppResult<()> {
    remove_radar_category_core(&RuntimeContext::from_app(&app), category_id).await
}

pub(crate) async fn clear_radar_alerts_core(ctx: &RuntimeContext) -> AppResult<()> {
    ctx.state().radar_alerts.write().await.clear();
    ctx.emit_if_window_open(EVENT_RADAR_UPDATED, ());
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn clear_radar_alerts(app: AppHandle, _state: State<'_, AppState>) -> AppResult<()> {
    clear_radar_alerts_core(&RuntimeContext::from_app(&app)).await
}

pub(crate) async fn ignore_radar_word_core(
    ctx: &RuntimeContext,
    word: String,
) -> AppResult<String> {
    let state = ctx.state();
    let clean = word.trim().to_lowercase();
    if clean.is_empty() {
        return Ok(clean);
    }

    {
        let mut cfg = state.config.write().await;
        let prefix = if cfg.giveaways.command_prefix.is_empty() {
            "!"
        } else {
            cfg.giveaways.command_prefix.as_str()
        };
        if clean.starts_with(prefix) {
            if !cfg
                .giveaways
                .blacklist
                .iter()
                .any(|x| x.eq_ignore_ascii_case(&clean))
            {
                cfg.giveaways.blacklist.push(clean.clone());
            }
        } else if !cfg
            .giveaways
            .plain_stopwords
            .iter()
            .any(|x| x.eq_ignore_ascii_case(&clean))
        {
            cfg.giveaways.plain_stopwords.push(clean.clone());
        }
        state.storage.save_config(&cfg)?;
    }

    let lang = state.lang();
    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: None,
        message: i18n::log_radar_word_ignored(lang, &clean),
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
    };
    state.push_log(entry.clone()).await;

    ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
    ctx.emit_if_window_open(EVENT_RADAR_UPDATED, ());
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(clean)
}

#[tauri::command]
pub async fn ignore_radar_word(
    app: AppHandle,
    _state: State<'_, AppState>,
    word: String,
) -> AppResult<String> {
    ignore_radar_word_core(&RuntimeContext::from_app(&app), word).await
}

pub(crate) async fn refresh_radar_now_core(ctx: &RuntimeContext) -> AppResult<()> {
    ctx.state().radar_notify.notify_one();
    Ok(())
}

#[tauri::command]
pub async fn refresh_radar_now(state: State<'_, AppState>) -> AppResult<()> {
    state.radar_notify.notify_one();
    Ok(())
}
