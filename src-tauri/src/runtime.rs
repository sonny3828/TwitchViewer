use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::error::{AppError, AppResult};
use crate::i18n::Lang;
use crate::models::state::AppState;

/// Application identifier matching `tauri.conf.json` (`identifier`).
pub const APP_IDENTIFIER: &str = "com.twitchviewer.app";

/// Unified runtime context shared across all background engines (`engine`, `radar`,
/// `discord_webhook`, `push_notify`, `web_ui`).
///
/// - `Desktop(AppHandle)`: full Tauri GUI + System Tray lifecycle.
/// - `Headless(Arc<AppState>)`: pure Tokio server mode with **zero** GTK / X11 / Tauri event loop.
#[derive(Clone)]
pub enum RuntimeContext {
    Desktop(AppHandle),
    Headless(Arc<AppState>),
}

impl RuntimeContext {
    pub fn from_app(app: &AppHandle) -> Self {
        Self::Desktop(app.clone())
    }

    pub fn from_headless(state: Arc<AppState>) -> Self {
        Self::Headless(state)
    }

    /// Borrows `&AppState` transparently in both Desktop and Headless modes.
    pub fn state(&self) -> &AppState {
        match self {
            Self::Desktop(app) => app.state::<AppState>().inner(),
            Self::Headless(arc) => arc.as_ref(),
        }
    }

    pub fn is_headless(&self) -> bool {
        matches!(self, Self::Headless(_))
    }

    pub fn emit_if_window_open<S: Serialize + Clone>(&self, event: &str, payload: S) {
        match self {
            Self::Desktop(app) => {
                // `tray::emit_if_window_open` also broadcasts to connected Web UI SSE clients.
                crate::system::tray::emit_if_window_open(app, event, payload);
            }
            Self::Headless(state) => {
                state.broadcast_web_event(event, &payload);
            }
        }
    }

    pub fn refresh_tray_state(
        &self,
        lang: Lang,
        paused: bool,
        watching_count: usize,
        irc_chats_count: usize,
    ) -> AppResult<()> {
        if let Self::Desktop(app) = self {
            crate::system::tray::refresh_tray_state(
                app,
                lang,
                paused,
                watching_count,
                irc_chats_count,
            )?;
        }
        Ok(())
    }
}

/// Emits a Tauri event if running in Desktop mode with an open WebView window (no-op in headless).
pub fn emit_if_window_open<S: Serialize + Clone>(ctx: &RuntimeContext, event: &str, payload: S) {
    ctx.emit_if_window_open(event, payload);
}

/// Refreshes the System Tray icon/menu/tooltip in Desktop mode (no-op in headless).
pub fn refresh_tray_state(
    ctx: &RuntimeContext,
    lang: Lang,
    paused: bool,
    watching_count: usize,
    irc_chats_count: usize,
) -> AppResult<()> {
    ctx.refresh_tray_state(lang, paused, watching_count, irc_chats_count)
}

/// Resolves the persistent application data directory in `--headless` mode without initializing
/// Tauri, matching Tauri v2's `app.path().app_data_dir()` layout on Linux, macOS, and Windows so
/// `config.json`, `state_cache.json`, `stats.json`, and `session.json` are seamlessly shared.
pub fn resolve_headless_data_dir() -> AppResult<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(appdata).join(APP_IDENTIFIER));
        }
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(profile)
                .join("AppData")
                .join("Roaming")
                .join(APP_IDENTIFIER));
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join(APP_IDENTIFIER));
        }
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(xdg).join(APP_IDENTIFIER));
        }
        if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
            return Ok(PathBuf::from(home)
                .join(".local")
                .join("share")
                .join(APP_IDENTIFIER));
        }
    }

    Err(AppError::System(
        "Unable to resolve application data directory (HOME / XDG_DATA_HOME / APPDATA unset)"
            .to_string(),
    ))
}
