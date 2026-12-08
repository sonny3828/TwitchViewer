pub mod commands;
pub mod discord_webhook;
pub mod engine;
pub mod error;
pub mod i18n;
pub mod models;
pub mod push_notify;
pub mod radar;
pub mod runtime;
pub mod storage;
pub mod system;
pub mod twitch;
pub mod updater;
pub mod web_ui;

use std::sync::atomic::Ordering;
use std::sync::Arc;

use chrono::Utc;
use tauri::{Manager, RunEvent};
use tauri_plugin_autostart::MacosLauncher;
use tracing_subscriber::EnvFilter;

use crate::models::config::LanguageSetting;
use crate::models::events::{LogAddedPayload, EVENT_LOG_ADDED, EVENT_STATE_CHANGED};
use crate::models::state::{AppState, LogCategory, LogEntry};
use crate::runtime::{resolve_headless_data_dir, RuntimeContext};
use crate::storage::json_store::JsonStorage;
use crate::system::notifications::{register_windows_aumid, send_clickable_url_toast};
use crate::system::tray::{ensure_main_window, init_tray};
use crate::twitch::auth::restore_and_validate_session;
use crate::twitch::gql::TwitchGqlClient;
use crate::web_ui::CliOptions;

const APP_ICON_128_PNG: &[u8] = include_bytes!("../icons/128x128.png");

pub fn run() {
    // Parse CLI flags BEFORE touching Tokio, Tauri, tao, GTK, or System Tray so
    // `--help`, `--version`, and `--headless` never require X11 / Wayland / DISPLAY.
    let cli_options = CliOptions::from_env();

    if cli_options.help {
        let lang = i18n::Lang::resolve(LanguageSetting::Auto);
        print!("{}", i18n::cli_help_text(lang, env!("CARGO_PKG_VERSION")));
        return;
    }

    if cli_options.version {
        println!("TwitchViewer {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    if let Some(ref new_password) = cli_options.set_web_password {
        let lang = i18n::Lang::resolve(LanguageSetting::Auto);
        let trimmed = new_password.trim();
        if trimmed.chars().count() < 4 {
            eprintln!("{}", i18n::err_web_password_too_short(lang));
            std::process::exit(1);
        }
        let data_dir = match resolve_headless_data_dir() {
            Ok(d) => d,
            Err(err) => {
                eprintln!("Error: {err}");
                std::process::exit(1);
            }
        };
        let storage = match JsonStorage::new(data_dir.clone()) {
            Ok(s) => s,
            Err(err) => {
                eprintln!("Error: {err}");
                std::process::exit(1);
            }
        };
        let mut config = storage.load_config().unwrap_or_default();
        config.web_ui.web_ui_password = trimmed.to_string();
        if let Err(err) = storage.save_config(&config) {
            eprintln!("Error: {err}");
            std::process::exit(1);
        }
        let cfg_path = data_dir.join(crate::storage::json_store::CONFIG_FILE);
        println!(
            "{}",
            i18n::cli_web_password_updated(lang, &cfg_path.to_string_lossy())
        );
        return;
    }

    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .try_init();

    // Use a lean Tokio runtime (2 worker threads) for minimal background RAM footprint.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("Failed to initialize Tokio runtime");

    if cli_options.headless {
        run_headless(runtime, cli_options);
        return;
    }

    let _runtime_guard = runtime.enter();
    tauri::async_runtime::set(runtime.handle().clone());

    let cli_for_setup = cli_options.clone();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let is_headless = app
                .try_state::<AppState>()
                .map(|s| s.cli_options.headless)
                .unwrap_or(false);
            if !is_headless {
                let _ = ensure_main_window(app);
            }
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--autostart"]),
        ))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            let app_handle = app.handle();
            let data_dir = app_handle
                .path()
                .app_data_dir()
                .expect("Unable to resolve app_data_dir");

            let storage = JsonStorage::new(data_dir.clone())
                .expect("Unable to initialize local JSON storage");

            let http = TwitchGqlClient::build_http_client()
                .expect("Unable to initialize HTTP/2 client");

            // Write app icon locally so Windows Toast notifications display the TwitchViewer icon
            let icon_path = data_dir.join("app-icon.png");
            if !icon_path.exists() {
                let _ = std::fs::write(&icon_path, APP_ICON_128_PNG);
            }
            if let Err(err) = register_windows_aumid(Some(&icon_path)) {
                tracing::warn!("Could not register Windows AUMID: {err}");
            }

            // Clean up any leftover *.exe.old from a previous portable self-update
            crate::updater::cleanup_old_portable_binaries();

            let config_existed = data_dir.join(crate::storage::json_store::CONFIG_FILE).exists();
            let mut config = storage.load_config().unwrap_or_default();
            for ch in &mut config.channels {
                ch.normalize_legacy();
            }
            let cache = storage.load_state_cache().unwrap_or_default();
            let stats = storage.load_stats().unwrap_or_default();

            // Determine whether to display post-update "What's New" Patch Notes modal automatically:
            // - Brand-new virgin install (no config.json and no saved patch notes): record current version silently.
            // - Upgrade from an older version (last_seen_version != CURRENT_VERSION) or saved pending patch notes: show modal!
            let has_pending_notes = crate::updater::load_saved_patch_notes(
                storage.base_dir(),
                crate::updater::CURRENT_VERSION,
            )
            .is_some();
            let pending_whats_new = if !config_existed && !has_pending_notes {
                config.system.last_seen_version = Some(crate::updater::CURRENT_VERSION.to_string());
                let _ = storage.save_config(&config);
                None
            } else if has_pending_notes
                || config.system.last_seen_version.as_deref()
                    != Some(crate::updater::CURRENT_VERSION)
            {
                Some(crate::updater::build_current_version_patch_notes(
                    storage.base_dir(),
                ))
            } else {
                None
            };

            let start_minimized =
                config.system.start_minimized_to_tray || cli_for_setup.autostart;

            let state = AppState::new(storage, http, config, cache, stats)
                .with_cli_options(cli_for_setup.clone());
            let initial_lang = state.lang();
            let app_handle_bg = app_handle.clone();
            tauri::async_runtime::block_on(async {
                *state.pending_whats_new.write().await = pending_whats_new;
                state
                    .push_log(LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::System,
                        channel_login: None,
                        message: i18n::log_engine_started(initial_lang),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: false,
                    })
                    .await;
            });

            app.manage(state);

            if let Err(err) = init_tray(&app_handle_bg, initial_lang, false, 0, 0) {
                tracing::warn!("System Tray unavailable in this desktop session: {err}");
            }

            let ctx = RuntimeContext::from_app(&app_handle_bg);

            // Launch background orchestrator (Hermes, multiplexed IRC, Spade, Scheduler, Giveaway detector)
            tauri::async_runtime::block_on(crate::engine::spawn_background_engine(ctx.clone()));

            // Launch independent anonymous Giveaways Radar engine (justinfan sharded IRC + public GQL)
            crate::radar::spawn_radar_engine(ctx.clone());

            // Launch non-blocking background In-App Updater (5s after start + every 6h)
            crate::updater::spawn_updater_task(ctx.clone());

            // Launch non-blocking background Discord Webhooks dispatcher
            crate::discord_webhook::spawn_discord_worker(ctx.clone());

            // Start opt-in embedded Web UI HTTP server ONLY if enabled via config or `--web-ui`
            let ctx_web = ctx.clone();
            tokio::spawn(async move {
                crate::web_ui::sync_web_ui_server(&ctx_web).await;
            });

            // Restore & validate saved Twitch session asynchronously without blocking UI startup
            let ctx_auth = ctx.clone();
            tokio::spawn(async move {
                restore_twitch_session_on_startup(ctx_auth).await;
            });

            if !start_minimized {
                ensure_main_window(&app_handle_bg)?;
            } else {
                tracing::info!("Started minimized directly into System Tray (0 WebView2 spawned).");
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::system::get_full_snapshot,
            commands::system::get_logs,
            commands::system::get_memory_metrics,
            commands::system::set_paused,
            commands::system::set_language,
            commands::system::update_system_config,
            commands::system::update_external_notifications_config,
            commands::system::test_external_notifications,
            commands::system::update_web_ui_config,
            commands::system::regenerate_web_ui_password,
            commands::system::get_autostart_status,
            commands::system::send_test_giveaway_notification,
            commands::system::simulate_giveaway_detection,
            commands::system::send_test_info_notification,
            commands::system::close_to_tray_now,
            commands::system::export_config_json,
            commands::system::import_config_json,
            commands::auth::start_twitch_device_flow,
            commands::auth::poll_twitch_device_flow,
            commands::auth::import_twitch_oauth_token,
            commands::auth::validate_saved_twitch_session,
            commands::auth::logout_twitch,
            commands::channels::add_channel,
            commands::channels::remove_channel,
            commands::channels::reorder_channels,
            commands::channels::update_channel_settings,
            commands::channels::set_slot_selection_mode,
            commands::channels::assign_watching_slot,
            commands::channels::select_drops_focus_channel,
            commands::channels::update_watching_config,
            commands::channels::update_giveaway_config,
            commands::channels::refresh_all_channels_now,
            commands::channels::refresh_drops_now,
            commands::channels::claim_drop_now,
            commands::channels::start_campaign_auto_farm,
            commands::channels::stop_campaign_auto_farm,
            commands::radar::get_radar_snapshot,
            commands::radar::set_radar_enabled,
            commands::radar::update_radar_settings,
            commands::radar::read_radar_text_file,
            commands::radar::import_radar_channels,
            commands::radar::toggle_radar_channel,
            commands::radar::remove_radar_channel,
            commands::radar::bulk_radar_tag_action,
            commands::radar::search_radar_categories,
            commands::radar::upsert_radar_category,
            commands::radar::remove_radar_category,
            commands::radar::clear_radar_alerts,
            commands::radar::ignore_radar_word,
            commands::radar::refresh_radar_now,
            commands::updater::get_updater_status,
            commands::updater::check_for_updates_now,
            commands::updater::download_and_install_update,
            commands::updater::acknowledge_whats_new,
            commands::updater::get_current_patch_notes,
            commands::discord::upsert_discord_webhook,
            commands::discord::remove_discord_webhook,
            commands::discord::toggle_discord_webhook,
            commands::discord::test_discord_webhook,
        ])
        .build(tauri::generate_context!())
        .expect("Error while building TwitchViewer Tauri application");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { api, .. } = event {
            let state = app_handle.state::<AppState>();
            if !state.is_quitting.load(Ordering::SeqCst) {
                api.prevent_exit();
            }
        }
    });
}

/// Pure Tokio `--headless` entry point (zero Tauri, zero GTK, zero X11 / Wayland / AppIndicator).
fn run_headless(runtime: tokio::runtime::Runtime, cli_options: CliOptions) {
    runtime.block_on(async move {
        let data_dir = match resolve_headless_data_dir() {
            Ok(d) => d,
            Err(err) => {
                tracing::error!("Failed to resolve data directory: {err}");
                std::process::exit(1);
            }
        };

        let storage = match JsonStorage::new(data_dir.clone()) {
            Ok(s) => s,
            Err(err) => {
                tracing::error!("Failed to initialize JSON storage in {:?}: {err}", data_dir);
                std::process::exit(1);
            }
        };

        let http = match TwitchGqlClient::build_http_client() {
            Ok(c) => c,
            Err(err) => {
                tracing::error!("Failed to initialize HTTP/2 client: {err}");
                std::process::exit(1);
            }
        };

        // Clean up any leftover `.old` binary from a previous headless self-update
        crate::updater::cleanup_old_portable_binaries();

        let config_existed = data_dir.join(crate::storage::json_store::CONFIG_FILE).exists();
        let mut config = storage.load_config().unwrap_or_default();
        for ch in &mut config.channels {
            ch.normalize_legacy();
        }
        let cache = storage.load_state_cache().unwrap_or_default();
        let stats = storage.load_stats().unwrap_or_default();

        let has_pending_notes = crate::updater::load_saved_patch_notes(
            storage.base_dir(),
            crate::updater::CURRENT_VERSION,
        )
        .is_some();
        let pending_whats_new = if !config_existed && !has_pending_notes {
            config.system.last_seen_version = Some(crate::updater::CURRENT_VERSION.to_string());
            let _ = storage.save_config(&config);
            None
        } else if has_pending_notes
            || config.system.last_seen_version.as_deref()
                != Some(crate::updater::CURRENT_VERSION)
        {
            Some(crate::updater::build_current_version_patch_notes(
                storage.base_dir(),
            ))
        } else {
            None
        };

        let state = Arc::new(
            AppState::new(storage, http, config, cache, stats).with_cli_options(cli_options),
        );
        *state.pending_whats_new.write().await = pending_whats_new;
        let initial_lang = state.lang();
        let data_dir_str = data_dir.to_string_lossy().to_string();

        let started_msg = i18n::log_headless_started(initial_lang, &data_dir_str);
        tracing::info!("{started_msg}");
        state
            .push_log(LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::System,
                channel_login: None,
                message: i18n::log_engine_started(initial_lang),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            })
            .await;
        state
            .push_log(LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::System,
                channel_login: None,
                message: started_msg,
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            })
            .await;

        let ctx = RuntimeContext::from_headless(state);

        // Start full background automation engine, Giveaways Radar, In-App Updater, Discord & ntfy dispatchers
        crate::engine::spawn_background_engine(ctx.clone()).await;
        crate::radar::spawn_radar_engine(ctx.clone());
        crate::updater::spawn_updater_task(ctx.clone());
        crate::discord_webhook::spawn_discord_worker(ctx.clone());

        // Start embedded HTTP Web UI server if `--web-ui` or `web_ui_enabled` is active
        crate::web_ui::sync_web_ui_server(&ctx).await;

        // Restore & validate saved Twitch session asynchronously
        let ctx_auth = ctx.clone();
        tokio::spawn(async move {
            restore_twitch_session_on_startup(ctx_auth).await;
        });

        wait_for_shutdown_signal().await;

        let lang = ctx.state().lang();
        tracing::info!("{}", i18n::log_headless_shutdown(lang));
        ctx.state().is_quitting.store(true, Ordering::SeqCst);
        crate::web_ui::stop_web_ui_server(&ctx).await;
    });
}

async fn wait_for_shutdown_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = match signal(SignalKind::terminate()) {
            Ok(s) => Some(s),
            Err(err) => {
                tracing::warn!("Could not install SIGTERM handler: {err}");
                None
            }
        };
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                if let Some(ref mut s) = sigterm {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }

    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

/// Restores & validates the saved Twitch OAuth session on startup (shared by Desktop & Headless).
async fn restore_twitch_session_on_startup(ctx: RuntimeContext) {
    let state = ctx.state();
    match restore_and_validate_session(&state.http).await {
        Ok((session, summary)) => {
            let lang = state.lang();
            let expired = summary.token_expired;
            let login = summary.login.clone();
            *state.session.write().await = session.clone();
            *state.auth.write().await = summary;
            state.broadcast_session_to_sockets(session.clone()).await;

            if expired {
                let msg = i18n::toast_session_expired_body(lang);
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Error,
                    channel_login: None,
                    message: msg.to_string(),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                };
                state.push_log(entry.clone()).await;
                ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
                let _ = send_clickable_url_toast(
                    i18n::toast_session_expired_title(lang),
                    msg,
                    None,
                    None,
                );
                let mut d_ev = crate::discord_webhook::DiscordDispatchEvent::new(
                    crate::models::config::WebhookEventType::SystemAlert,
                    crate::discord_webhook::DiscordEventSource::System,
                );
                d_ev.title_override = Some(i18n::toast_session_expired_title(lang).to_string());
                d_ev.description = Some(msg.to_string());
                state.dispatch_discord(d_ev);
            } else if let Some(user) = login {
                let msg = i18n::log_session_restored(lang, &user);
                tracing::info!("{msg}");
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::System,
                    channel_login: None,
                    message: msg,
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                };
                state.push_log(entry.clone()).await;
                ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
                if let Some(ref sess) = session {
                    crate::commands::auth::log_oauth_validation_diagnostic(&ctx, sess).await;
                }
            }
            ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
        }
        Err(err) => {
            tracing::warn!("Session restore check failed: {err}");
        }
    }
}
