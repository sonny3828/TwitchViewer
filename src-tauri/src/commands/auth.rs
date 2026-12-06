use chrono::Utc;
use tauri::{AppHandle, State};

use crate::error::AppResult;
use crate::i18n;
use crate::models::events::{LogAddedPayload, EVENT_LOG_ADDED, EVENT_STATE_CHANGED};
use crate::models::state::{AppState, AuthSummary, LogCategory, LogEntry};
use crate::storage::secrets;
use crate::system::tray::emit_if_window_open;
use crate::twitch::auth::{
    import_manual_token, poll_device_code_once, restore_and_validate_session,
    start_device_code_flow, DeviceCodeStart, DevicePollResult,
};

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
            };
            state.push_log(entry.clone()).await;
            emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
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
    };
    state.push_log(entry.clone()).await;
    emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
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
    state.broadcast_session_to_sockets(session).await;
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(summary)
}

#[tauri::command]
pub async fn logout_twitch(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    let lang = state.lang();
    secrets::clear_session()?;
    *state.session.write().await = None;
    *state.auth.write().await = AuthSummary::default();
    state.broadcast_session_to_sockets(None).await;

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: None,
        message: i18n::log_logged_out(lang),
        giveaway_command: None,
        giveaway_auto_sent: None,
    };
    state.push_log(entry.clone()).await;
    emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(())
}
