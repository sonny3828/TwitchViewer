use tauri::{AppHandle, State};

use crate::discord_webhook::{
    is_valid_discord_webhook_url, send_test_webhook, DiscordTestResult,
};
use crate::error::{AppError, AppResult};
use crate::i18n;
use crate::models::config::{DiscordWebhookConfig, WebhookEventType};
use crate::models::events::EVENT_STATE_CHANGED;
use crate::models::state::AppState;
use crate::runtime::RuntimeContext;

pub(crate) async fn upsert_discord_webhook_core(
    ctx: &RuntimeContext,
    mut webhook: DiscordWebhookConfig,
) -> AppResult<DiscordWebhookConfig> {
    let state = ctx.state();
    let lang = state.lang();
    webhook.name = webhook.name.trim().to_string();
    webhook.webhook_url = webhook.webhook_url.trim().to_string();

    if webhook.name.is_empty() {
        return Err(AppError::InvalidConfig(i18n::err_discord_empty_name(lang)));
    }
    if !is_valid_discord_webhook_url(&webhook.webhook_url) {
        return Err(AppError::InvalidConfig(i18n::err_discord_invalid_url(lang)));
    }
    if webhook.id.trim().is_empty() {
        webhook.id = uuid::Uuid::new_v4().to_string();
    }
    webhook.custom_username = webhook
        .custom_username
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    webhook.tag_filters = webhook
        .tag_filters
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    for rule in &mut webhook.events {
        rule.mention_target = rule
            .mention_target
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);
    }

    {
        let mut cfg = state.config.write().await;
        if let Some(existing) = cfg
            .discord_webhooks
            .iter_mut()
            .find(|w| w.id == webhook.id)
        {
            *existing = webhook.clone();
        } else {
            cfg.discord_webhooks.push(webhook.clone());
        }
        state.storage.save_config(&cfg)?;
    }

    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(webhook)
}

#[tauri::command]
pub async fn upsert_discord_webhook(
    app: AppHandle,
    _state: State<'_, AppState>,
    webhook: DiscordWebhookConfig,
) -> AppResult<DiscordWebhookConfig> {
    upsert_discord_webhook_core(&RuntimeContext::from_app(&app), webhook).await
}

pub(crate) async fn remove_discord_webhook_core(
    ctx: &RuntimeContext,
    webhook_id: String,
) -> AppResult<()> {
    let state = ctx.state();
    {
        let mut cfg = state.config.write().await;
        cfg.discord_webhooks.retain(|w| w.id != webhook_id);
        state.storage.save_config(&cfg)?;
    }
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn remove_discord_webhook(
    app: AppHandle,
    _state: State<'_, AppState>,
    webhook_id: String,
) -> AppResult<()> {
    remove_discord_webhook_core(&RuntimeContext::from_app(&app), webhook_id).await
}

pub(crate) async fn toggle_discord_webhook_core(
    ctx: &RuntimeContext,
    webhook_id: String,
    enabled: bool,
) -> AppResult<()> {
    let state = ctx.state();
    {
        let mut cfg = state.config.write().await;
        if let Some(w) = cfg
            .discord_webhooks
            .iter_mut()
            .find(|w| w.id == webhook_id)
        {
            w.enabled = enabled;
        }
        state.storage.save_config(&cfg)?;
    }
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn toggle_discord_webhook(
    app: AppHandle,
    _state: State<'_, AppState>,
    webhook_id: String,
    enabled: bool,
) -> AppResult<()> {
    toggle_discord_webhook_core(&RuntimeContext::from_app(&app), webhook_id, enabled).await
}

pub(crate) async fn test_discord_webhook_core(
    ctx: &RuntimeContext,
    webhook: DiscordWebhookConfig,
    event_type: Option<WebhookEventType>,
) -> AppResult<DiscordTestResult> {
    let state = ctx.state();
    let lang = state.lang();
    send_test_webhook(&state.http, &webhook, event_type, lang).await
}

#[tauri::command]
pub async fn test_discord_webhook(
    state: State<'_, AppState>,
    webhook: DiscordWebhookConfig,
    event_type: Option<WebhookEventType>,
) -> AppResult<DiscordTestResult> {
    let lang = state.lang();
    send_test_webhook(&state.http, &webhook, event_type, lang).await
}
