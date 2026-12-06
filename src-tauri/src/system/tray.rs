use std::sync::atomic::Ordering;

use chrono::Utc;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use crate::error::{AppError, AppResult};
use crate::models::events::{PausedChangedPayload, EVENT_PAUSED_CHANGED};
use crate::models::state::{AppState, LogCategory, LogEntry};

pub const MAIN_WINDOW_LABEL: &str = "main";
pub const TRAY_ID: &str = "main-tray";

pub const MENU_OPEN: &str = "tray_open";
pub const MENU_STATUS: &str = "tray_status";
pub const MENU_TOGGLE_PAUSE: &str = "tray_toggle_pause";
pub const MENU_QUIT: &str = "tray_quit";

const ICON_ACTIVE_PNG: &[u8] = include_bytes!("../../icons/tray-active.png");
const ICON_PAUSED_PNG: &[u8] = include_bytes!("../../icons/tray-paused.png");

pub fn init_tray(
    app: &AppHandle,
    paused: bool,
    watching_count: usize,
    irc_chats_count: usize,
) -> AppResult<()> {
    let menu = build_tray_menu(app, paused, watching_count, irc_chats_count)?;
    let icon = load_tray_icon(paused)?;
    let tooltip = format_tooltip(paused, watching_count, irc_chats_count);

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip(&tooltip)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            match id {
                MENU_OPEN => {
                    let _ = ensure_main_window(app);
                }
                MENU_TOGGLE_PAUSE => {
                    let app_clone = app.clone();
                    tauri::async_runtime::spawn(async move {
                        let state = app_clone.state::<AppState>();
                        let prev = state.paused.load(Ordering::Relaxed);
                        let next = !prev;
                        state.paused.store(next, Ordering::Relaxed);
                        state.engine_notify.notify_one();

                        let watching = if next { 0 } else { state.watching_count().await };
                        let chats = if next { 0 } else { state.irc_joined_count().await };
                        let _ = refresh_tray_state(&app_clone, next, watching, chats);

                        state
                            .push_log(LogEntry {
                                id: uuid::Uuid::new_v4().to_string(),
                                timestamp: Utc::now(),
                                category: LogCategory::System,
                                channel_login: None,
                                message: if next {
                                    "Moteur mis en pause depuis le System Tray.".to_string()
                                } else {
                                    "Moteur repris depuis le System Tray.".to_string()
                                },
                                giveaway_command: None,
                                giveaway_auto_sent: None,
                            })
                            .await;

                        emit_if_window_open(
                            &app_clone,
                            EVENT_PAUSED_CHANGED,
                            PausedChangedPayload { paused: next },
                        );
                    });
                }
                MENU_QUIT => {
                    let state = app.state::<AppState>();
                    state.is_quitting.store(true, Ordering::SeqCst);
                    app.exit(0);
                }
                _ => {}
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = ensure_main_window(tray.app_handle());
            }
        })
        .build(app)
        .map_err(|e| AppError::System(e.to_string()))?;

    Ok(())
}

pub fn refresh_tray_state(
    app: &AppHandle,
    paused: bool,
    watching_count: usize,
    irc_chats_count: usize,
) -> AppResult<()> {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let menu = build_tray_menu(app, paused, watching_count, irc_chats_count)?;
        let icon = load_tray_icon(paused)?;
        let tooltip = format_tooltip(paused, watching_count, irc_chats_count);

        tray.set_menu(Some(menu))
            .map_err(|e| AppError::System(e.to_string()))?;
        tray.set_icon(Some(icon))
            .map_err(|e| AppError::System(e.to_string()))?;
        tray.set_tooltip(Some(&tooltip))
            .map_err(|e| AppError::System(e.to_string()))?;
    }
    Ok(())
}

/// Ensures the main WebView window exists and is focused.
/// If it was previously destroyed on close (`X`) to reclaim WebView2 RAM,
/// it is recreated cleanly on demand.
pub fn ensure_main_window(app: &AppHandle) -> AppResult<()> {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
        return Ok(());
    }

    let state = app.state::<AppState>();
    state.webview_reopen_count.fetch_add(1, Ordering::Relaxed);

    let window = WebviewWindowBuilder::new(
        app,
        MAIN_WINDOW_LABEL,
        WebviewUrl::App("index.html".into()),
    )
    .title("TwitchViewer")
    .inner_size(1140.0, 740.0)
    .min_inner_size(860.0, 580.0)
    .center()
    .resizable(true)
    .build()
    .map_err(|e| AppError::System(e.to_string()))?;

    let app_handle = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { .. } = event {
            let state = app_handle.state::<AppState>();
            let close_to_tray = state
                .config
                .try_read()
                .map(|c| c.system.close_to_tray)
                .unwrap_or(true);

            if close_to_tray {
                tracing::info!(
                    "Main window closed: destroying WebView2 and staying in System Tray."
                );
            } else {
                state.is_quitting.store(true, Ordering::SeqCst);
            }
        }
    });

    Ok(())
}

/// Emits a Tauri event ONLY if the main WebView window is currently alive.
pub fn emit_if_window_open<S: serde::Serialize + Clone>(
    app: &AppHandle,
    event: &str,
    payload: S,
) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        let _ = window.emit(event, payload);
    }
}

fn build_tray_menu(
    app: &AppHandle,
    paused: bool,
    watching_count: usize,
    irc_chats_count: usize,
) -> AppResult<Menu<tauri::Wry>> {
    let open_item = MenuItem::with_id(app, MENU_OPEN, "Ouvrir TwitchViewer", true, None::<&str>)
        .map_err(|e| AppError::System(e.to_string()))?;

    let status_label = format_status_label(paused, watching_count, irc_chats_count);
    let status_item = MenuItem::with_id(app, MENU_STATUS, status_label, false, None::<&str>)
        .map_err(|e| AppError::System(e.to_string()))?;

    let sep1 = PredefinedMenuItem::separator(app).map_err(|e| AppError::System(e.to_string()))?;

    let pause_label = if paused {
        "Reprendre"
    } else {
        "Mettre en pause"
    };
    let toggle_pause_item =
        MenuItem::with_id(app, MENU_TOGGLE_PAUSE, pause_label, true, None::<&str>)
            .map_err(|e| AppError::System(e.to_string()))?;

    let sep2 = PredefinedMenuItem::separator(app).map_err(|e| AppError::System(e.to_string()))?;

    let quit_item = MenuItem::with_id(app, MENU_QUIT, "Quitter complètement", true, None::<&str>)
        .map_err(|e| AppError::System(e.to_string()))?;

    Menu::with_items(
        app,
        &[
            &open_item,
            &status_item,
            &sep1,
            &toggle_pause_item,
            &sep2,
            &quit_item,
        ],
    )
    .map_err(|e| AppError::System(e.to_string()))
}

fn load_tray_icon(paused: bool) -> AppResult<Image<'static>> {
    let bytes = if paused {
        ICON_PAUSED_PNG
    } else {
        ICON_ACTIVE_PNG
    };
    Image::from_bytes(bytes)
        .map(|img| img.to_owned())
        .map_err(|e| AppError::System(e.to_string()))
}

pub fn format_status_label(paused: bool, watching_count: usize, irc_chats_count: usize) -> String {
    if paused {
        "Statut : En pause".to_string()
    } else {
        let w_label = if watching_count <= 1 {
            format!("{watching_count} visionnage actif")
        } else {
            format!("{watching_count} visionnages actifs")
        };
        let c_label = if irc_chats_count <= 1 {
            format!("{irc_chats_count} chat surveillé")
        } else {
            format!("{irc_chats_count} chats surveillés")
        };
        format!("{w_label} / {c_label}")
    }
}

fn format_tooltip(paused: bool, watching_count: usize, irc_chats_count: usize) -> String {
    format!(
        "TwitchViewer — {}",
        format_status_label(paused, watching_count, irc_chats_count)
    )
}

#[cfg(test)]
mod tests {
    use super::format_status_label;

    #[test]
    fn formats_two_tier_tray_status_labels() {
        assert_eq!(
            format_status_label(false, 2, 5),
            "2 visionnages actifs / 5 chats surveillés"
        );
        assert_eq!(
            format_status_label(false, 1, 1),
            "1 visionnage actif / 1 chat surveillé"
        );
        assert_eq!(format_status_label(true, 0, 0), "Statut : En pause");
    }
}
