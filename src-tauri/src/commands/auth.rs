use chrono::Utc;
use tauri::{AppHandle, State};

use crate::error::AppResult;
use crate::i18n;
use crate::models::events::{LogAddedPayload, EVENT_LOG_ADDED, EVENT_STATE_CHANGED};
use crate::models::state::{AppState, AuthSummary, LogCategory, LogEntry};
use crate::runtime::RuntimeContext;
use crate::storage::secrets;
use crate::system::tray::emit_if_window_open;
use crate::twitch::auth::{
    import_manual_token, poll_device_code_once, restore_and_validate_session,
    start_device_code_flow, validate_token, DeviceCodeStart, DevicePollResult,
};
use crate::storage::secrets::StoredSession;

/// Calls `GET https://id.twitch.tv/oauth2/validate` (without ever logging the raw token)
/// and emits a clear diagnostic entry in the Logs tab with the exact validated `client_id`,
/// `login`, and `scopes`.
pub async fn log_oauth_validation_diagnostic(ctx: &RuntimeContext, session: &StoredSession) {
    let state = ctx.state();
    if !state.is_debug_mode() {
        return;
    }
    let lang = state.lang();
    let (via_validate, login, client_id, scopes) =
        match validate_token(&state.http, &session.access_token).await {
            Ok(v) => (
                true,
                if v.login.is_empty() {
                    session.login.clone()
                } else {
                    v.login
                },
                if v.client_id.is_empty() {
                    session.client_id.clone()
                } else {
                    v.client_id
                },
                v.scopes.unwrap_or_else(|| session.scopes.clone()),
            ),
            Err(_) => (
                false,
                session.login.clone(),
                session.client_id.clone(),
                session.scopes.clone(),
            ),
        };

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: None,
        message: i18n::log_oauth_validated(lang, &login, &client_id, &scopes, via_validate),
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: true,
    };
    if state.push_log(entry.clone()).await {
        ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
    }

    if client_id == crate::twitch::constants::CLIENT_ID_DEVICE_TV
        || (client_id != crate::twitch::constants::CLIENT_ID_WEB
            && client_id != crate::twitch::constants::CLIENT_ID_ANDROID)
    {
        let override_entry = LogEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            category: LogCategory::Drops,
            channel_login: None,
            message: i18n::log_auth_console_token_override(
                lang,
                &client_id,
                crate::twitch::constants::CLIENT_ID_WEB,
            ),
            giveaway_command: None,
            giveaway_auto_sent: None,
            is_debug: true,
        };
        if state.push_log(override_entry.clone()).await {
            ctx.emit_if_window_open(
                EVENT_LOG_ADDED,
                LogAddedPayload {
                    entry: override_entry,
                },
            );
        }
    }
}

#[tauri::command]
pub async fn start_twitch_device_flow(
    state: State<'_, AppState>,
    custom_client_id: Option<String>,
) -> AppResult<DeviceCodeStart> {
    start_device_code_flow(&state.http, custom_client_id.as_deref()).await
}

#[tauri::command]
pub async fn poll_twitch_device_flow(
    app: AppHandle,
    state: State<'_, AppState>,
    device_code: String,
    client_id: String,
) -> AppResult<DevicePollResult> {
    let result = poll_device_code_once(&state.http, &device_code, &client_id).await?;
    if let DevicePollResult::Authorized { ref summary } = result {
        if let Ok(Some(saved)) = secrets::load_session() {
            let lang = state.lang();
            *state.session.write().await = Some(saved.clone());
            *state.auth.write().await = summary.clone();
            state.broadcast_session_to_sockets(Some(saved)).await;

            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::System,
                channel_login: None,
                message: i18n::log_device_login(
                    lang,
                    summary.login.as_deref().unwrap_or("?"),
                    summary.has_chat_read,
                    summary.has_chat_edit,
                ),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            state.push_log(entry.clone()).await;
            emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            if let Some(sess) = state.session.read().await.clone() {
                log_oauth_validation_diagnostic(&RuntimeContext::from_app(&app), &sess).await;
            }
            emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
        }
    }
    Ok(result)
}

#[tauri::command]
pub async fn import_twitch_oauth_token(
    app: AppHandle,
    state: State<'_, AppState>,
    raw_token: String,
) -> AppResult<AuthSummary> {
    let lang = state.lang();
    let (session, summary) = import_manual_token(&state.http, &raw_token).await?;
    *state.session.write().await = Some(session.clone());
    *state.auth.write().await = summary.clone();
    state.broadcast_session_to_sockets(Some(session)).await;

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: None,
        message: i18n::log_manual_login(
            lang,
            summary.login.as_deref().unwrap_or("?"),
            summary.has_chat_read,
            summary.has_chat_edit,
        ),
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
    };
    state.push_log(entry.clone()).await;
    emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    if let Some(sess) = state.session.read().await.clone() {
        log_oauth_validation_diagnostic(&RuntimeContext::from_app(&app), &sess).await;
    }
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(summary)
}

#[tauri::command]
pub async fn validate_saved_twitch_session(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<AuthSummary> {
    let (session, summary) = restore_and_validate_session(&state.http).await?;
    *state.session.write().await = session.clone();
    *state.auth.write().await = summary.clone();
    state.broadcast_session_to_sockets(session.clone()).await;
    if let Some(sess) = session {
        log_oauth_validation_diagnostic(&RuntimeContext::from_app(&app), &sess).await;
    }
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(summary)
}

#[tauri::command]
pub async fn logout_twitch(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    let lang = state.lang();
    secrets::clear_session()?;
    *state.session.write().await = None;
    *state.auth.write().await = AuthSummary::default();
    *state.auto_farm.write().await = crate::models::state::DropsAutoFarmState::default();
    state.broadcast_session_to_sockets(None).await;

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: None,
        message: i18n::log_logged_out(lang),
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
    };
    state.push_log(entry.clone()).await;
    emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(())
}
