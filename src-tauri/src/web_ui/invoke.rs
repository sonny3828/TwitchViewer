use serde::Deserialize;
use serde_json::Value;

use crate::commands::{auth, channels, discord, radar, system, updater};
use crate::error::{AppError, AppResult};
use crate::models::config::{
    DiscordWebhookConfig, ExternalNotificationsConfig, GiveawayConfig, LanguageSetting,
    RadarCategoryConfig, SlotSelectionMode, SystemConfig, WatchGoalConfig, WatchingConfig,
    WebUiConfig, WebhookEventType,
};
use crate::runtime::RuntimeContext;

fn parse_args<T: for<'de> Deserialize<'de>>(args: Value) -> AppResult<T> {
    let obj = if args.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        args
    };
    serde_json::from_value(obj)
        .map_err(|e| AppError::InvalidConfig(format!("Invalid invoke arguments: {e}")))
}

fn ok_json<T: serde::Serialize>(res: AppResult<T>) -> AppResult<Value> {
    let val = res?;
    Ok(serde_json::to_value(val)?)
}

/// Preserves 3-state semantics (`absent -> None`, `null -> Some(None)`, `value -> Some(Some(v))`).
fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

/// Universal Web UI IPC dispatcher (`POST /api/invoke`), routing every command name
/// to the exact same Rust core functions and shared `AppState` as Tauri Desktop IPC.
pub async fn dispatch_invoke(ctx: &RuntimeContext, cmd: &str, args: Value) -> AppResult<Value> {
    match cmd {
        // ---- System & Lifecycle ----
        "get_full_snapshot" => ok_json(system::get_full_snapshot_core(ctx).await),
        "get_logs" => ok_json(system::get_logs_core(ctx).await),
        "get_memory_metrics" => ok_json(system::get_memory_metrics_core().await),
        "set_paused" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                paused: bool,
            }
            let a: A = parse_args(args)?;
            ok_json(system::set_paused_core(ctx, a.paused).await)
        }
        "set_language" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                language: LanguageSetting,
            }
            let a: A = parse_args(args)?;
            ok_json(system::set_language_core(ctx, a.language).await)
        }
        "update_system_config" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                system: SystemConfig,
            }
            let a: A = parse_args(args)?;
            ok_json(system::update_system_config_core(ctx, a.system).await)
        }
        "update_external_notifications_config" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                config: ExternalNotificationsConfig,
            }
            let a: A = parse_args(args)?;
            ok_json(system::update_external_notifications_config_core(ctx, a.config).await)
        }
        "test_external_notifications" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                config: ExternalNotificationsConfig,
            }
            let a: A = parse_args(args)?;
            ok_json(system::test_external_notifications_core(ctx, a.config).await)
        }
        "update_web_ui_config" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                config: WebUiConfig,
            }
            let a: A = parse_args(args)?;
            ok_json(system::update_web_ui_config_core(ctx, a.config).await)
        }
        "regenerate_web_ui_password" => {
            ok_json(system::regenerate_web_ui_password_core(ctx).await)
        }
        "get_autostart_status" => ok_json(system::get_autostart_status_core(ctx).await),
        "send_test_giveaway_notification" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "channel_login")]
                channel_login: String,
                command: String,
                #[serde(alias = "unique_users")]
                unique_users: usize,
                #[serde(alias = "auto_sent")]
                auto_sent: bool,
            }
            let a: A = parse_args(args)?;
            ok_json(
                system::send_test_giveaway_notification_core(
                    ctx,
                    a.channel_login,
                    a.command,
                    a.unique_users,
                    a.auto_sent,
                )
                .await,
            )
        }
        "simulate_giveaway_detection" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "channel_login")]
                channel_login: String,
                command: String,
            }
            let a: A = parse_args(args)?;
            ok_json(
                system::simulate_giveaway_detection_core(ctx, a.channel_login, a.command).await,
            )
        }
        "send_test_info_notification" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                title: String,
                body: String,
                #[serde(default)]
                url: Option<String>,
            }
            let a: A = parse_args(args)?;
            ok_json(system::send_test_info_notification_core(ctx, a.title, a.body, a.url).await)
        }
        "close_to_tray_now" => ok_json(system::close_to_tray_now_core(ctx).await),
        "export_config_json" => {
            #[derive(Deserialize)]
            struct A {
                path: String,
            }
            let a: A = parse_args(args)?;
            ok_json(system::export_config_json_core(ctx, a.path).await)
        }
        "import_config_json" => {
            #[derive(Deserialize)]
            struct A {
                path: String,
            }
            let a: A = parse_args(args)?;
            ok_json(system::import_config_json_core(ctx, a.path).await)
        }
        "export_config_json_string" => {
            ok_json(system::export_config_json_string_core(ctx).await)
        }
        "import_config_json_string" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "raw_json")]
                raw_json: String,
            }
            let a: A = parse_args(args)?;
            ok_json(system::import_config_json_string_core(ctx, a.raw_json).await)
        }

        // ---- Twitch Auth (Device Code Flow & Manual Token — 100% remote browser compatible) ----
        "start_twitch_device_flow" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(default, alias = "custom_client_id")]
                custom_client_id: Option<String>,
            }
            let a: A = parse_args(args)?;
            ok_json(auth::start_twitch_device_flow_core(ctx, a.custom_client_id).await)
        }
        "poll_twitch_device_flow" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "device_code")]
                device_code: String,
                #[serde(alias = "client_id")]
                client_id: String,
            }
            let a: A = parse_args(args)?;
            ok_json(auth::poll_twitch_device_flow_core(ctx, a.device_code, a.client_id).await)
        }
        "import_twitch_oauth_token" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "raw_token")]
                raw_token: String,
            }
            let a: A = parse_args(args)?;
            ok_json(auth::import_twitch_oauth_token_core(ctx, a.raw_token).await)
        }
        "validate_saved_twitch_session" => {
            ok_json(auth::validate_saved_twitch_session_core(ctx).await)
        }
        "logout_twitch" => ok_json(auth::logout_twitch_core(ctx).await),

        // ---- Channels, Slots, Drops & Giveaways ----
        "add_channel" => {
            #[derive(Deserialize)]
            struct A {
                login: String,
            }
            let a: A = parse_args(args)?;
            ok_json(channels::add_channel_core(ctx, a.login).await)
        }
        "remove_channel" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "channel_id")]
                channel_id: String,
            }
            let a: A = parse_args(args)?;
            ok_json(channels::remove_channel_core(ctx, a.channel_id).await)
        }
        "reorder_channels" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "ordered_channel_ids")]
                ordered_channel_ids: Vec<String>,
            }
            let a: A = parse_args(args)?;
            ok_json(channels::reorder_channels_core(ctx, a.ordered_channel_ids).await)
        }
        "update_channel_settings" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "channel_id")]
                channel_id: String,
                #[serde(default)]
                enabled: Option<bool>,
                #[serde(default, alias = "giveaway_monitor")]
                giveaway_monitor: Option<bool>,
                #[serde(
                    default,
                    alias = "giveaway_auto_send",
                    deserialize_with = "deserialize_double_option"
                )]
                giveaway_auto_send: Option<Option<bool>>,
                #[serde(
                    default,
                    alias = "watch_goal",
                    deserialize_with = "deserialize_double_option"
                )]
                watch_goal: Option<Option<WatchGoalConfig>>,
                #[serde(default, alias = "reset_watch_goal_progress")]
                reset_watch_goal_progress: Option<bool>,
            }
            let a: A = parse_args(args)?;
            ok_json(
                channels::update_channel_settings_core(
                    ctx,
                    a.channel_id,
                    a.enabled,
                    a.giveaway_monitor,
                    a.giveaway_auto_send,
                    a.watch_goal,
                    a.reset_watch_goal_progress,
                )
                .await,
            )
        }
        "set_slot_selection_mode" => {
            #[derive(Deserialize)]
            struct A {
                mode: SlotSelectionMode,
            }
            let a: A = parse_args(args)?;
            ok_json(channels::set_slot_selection_mode_core(ctx, a.mode).await)
        }
        "assign_watching_slot" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                slot: u8,
                #[serde(default, alias = "channel_login")]
                channel_login: Option<String>,
            }
            let a: A = parse_args(args)?;
            ok_json(channels::assign_watching_slot_core(ctx, a.slot, a.channel_login).await)
        }
        "select_drops_focus_channel" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "channel_login")]
                channel_login: String,
            }
            let a: A = parse_args(args)?;
            ok_json(channels::select_drops_focus_channel_core(ctx, a.channel_login).await)
        }
        "update_watching_config" => {
            #[derive(Deserialize)]
            struct A {
                watching: WatchingConfig,
            }
            let a: A = parse_args(args)?;
            ok_json(channels::update_watching_config_core(ctx, a.watching).await)
        }
        "update_giveaway_config" => {
            #[derive(Deserialize)]
            struct A {
                giveaways: GiveawayConfig,
            }
            let a: A = parse_args(args)?;
            ok_json(channels::update_giveaway_config_core(ctx, a.giveaways).await)
        }
        "refresh_all_channels_now" => ok_json(channels::refresh_all_channels_now_core(ctx).await),
        "refresh_drops_now" => ok_json(channels::refresh_drops_now_core(ctx).await),
        "claim_drop_now" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "drop_instance_id")]
                drop_instance_id: String,
            }
            let a: A = parse_args(args)?;
            ok_json(channels::claim_drop_now_core(ctx, a.drop_instance_id).await)
        }
        "start_campaign_auto_farm" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "campaign_id")]
                campaign_id: String,
            }
            let a: A = parse_args(args)?;
            ok_json(channels::start_campaign_auto_farm_core(ctx, a.campaign_id).await)
        }
        "stop_campaign_auto_farm" => ok_json(channels::stop_campaign_auto_farm_core(ctx).await),

        // ---- Anonymous Giveaways Radar ----
        "get_radar_snapshot" => ok_json(radar::get_radar_snapshot_core(ctx).await),
        "set_radar_enabled" => {
            #[derive(Deserialize)]
            struct A {
                enabled: bool,
            }
            let a: A = parse_args(args)?;
            ok_json(radar::set_radar_enabled_core(ctx, a.enabled).await)
        }
        "update_radar_settings" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "max_online_channels")]
                max_online_channels: usize,
                #[serde(alias = "windows_notifications")]
                windows_notifications: bool,
            }
            let a: A = parse_args(args)?;
            ok_json(
                radar::update_radar_settings_core(
                    ctx,
                    a.max_online_channels,
                    a.windows_notifications,
                )
                .await,
            )
        }
        "read_radar_text_file" => {
            #[derive(Deserialize)]
            struct A {
                path: String,
            }
            let a: A = parse_args(args)?;
            ok_json(radar::read_radar_text_file_core(ctx, a.path).await)
        }
        "import_radar_channels" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "raw_text")]
                raw_text: String,
                #[serde(default)]
                tag: Option<String>,
            }
            let a: A = parse_args(args)?;
            ok_json(radar::import_radar_channels_core(ctx, a.raw_text, a.tag).await)
        }
        "toggle_radar_channel" => {
            #[derive(Deserialize)]
            struct A {
                login: String,
                enabled: bool,
            }
            let a: A = parse_args(args)?;
            ok_json(radar::toggle_radar_channel_core(ctx, a.login, a.enabled).await)
        }
        "remove_radar_channel" => {
            #[derive(Deserialize)]
            struct A {
                login: String,
            }
            let a: A = parse_args(args)?;
            ok_json(radar::remove_radar_channel_core(ctx, a.login).await)
        }
        "bulk_radar_tag_action" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                tag: String,
                action: String,
                #[serde(default, alias = "new_tag")]
                new_tag: Option<String>,
            }
            let a: A = parse_args(args)?;
            ok_json(radar::bulk_radar_tag_action_core(ctx, a.tag, a.action, a.new_tag).await)
        }
        "search_radar_categories" => {
            #[derive(Deserialize)]
            struct A {
                query: String,
            }
            let a: A = parse_args(args)?;
            ok_json(radar::search_radar_categories_core(ctx, a.query).await)
        }
        "upsert_radar_category" => {
            #[derive(Deserialize)]
            struct A {
                category: RadarCategoryConfig,
            }
            let a: A = parse_args(args)?;
            ok_json(radar::upsert_radar_category_core(ctx, a.category).await)
        }
        "remove_radar_category" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "category_id")]
                category_id: String,
            }
            let a: A = parse_args(args)?;
            ok_json(radar::remove_radar_category_core(ctx, a.category_id).await)
        }
        "clear_radar_alerts" => ok_json(radar::clear_radar_alerts_core(ctx).await),
        "ignore_radar_word" => {
            #[derive(Deserialize)]
            struct A {
                word: String,
            }
            let a: A = parse_args(args)?;
            ok_json(radar::ignore_radar_word_core(ctx, a.word).await)
        }
        "refresh_radar_now" => ok_json(radar::refresh_radar_now_core(ctx).await),

        // ---- Updater & Patch Notes ----
        "get_updater_status" => ok_json(updater::get_updater_status_core(ctx).await),
        "check_for_updates_now" => ok_json(updater::check_for_updates_now_core(ctx).await),
        "download_and_install_update" => {
            ok_json(updater::download_and_install_update_core(ctx).await)
        }
        "acknowledge_whats_new" => ok_json(updater::acknowledge_whats_new_core(ctx).await),
        "get_current_patch_notes" => ok_json(updater::get_current_patch_notes_core(ctx).await),

        // ---- Multi-Channel Discord Webhooks ----
        "upsert_discord_webhook" => {
            #[derive(Deserialize)]
            struct A {
                webhook: DiscordWebhookConfig,
            }
            let a: A = parse_args(args)?;
            ok_json(discord::upsert_discord_webhook_core(ctx, a.webhook).await)
        }
        "remove_discord_webhook" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "webhook_id")]
                webhook_id: String,
            }
            let a: A = parse_args(args)?;
            ok_json(discord::remove_discord_webhook_core(ctx, a.webhook_id).await)
        }
        "toggle_discord_webhook" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                #[serde(alias = "webhook_id")]
                webhook_id: String,
                enabled: bool,
            }
            let a: A = parse_args(args)?;
            ok_json(discord::toggle_discord_webhook_core(ctx, a.webhook_id, a.enabled).await)
        }
        "test_discord_webhook" => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct A {
                webhook: DiscordWebhookConfig,
                #[serde(default, alias = "event_type")]
                event_type: Option<WebhookEventType>,
            }
            let a: A = parse_args(args)?;
            ok_json(discord::test_discord_webhook_core(ctx, a.webhook, a.event_type).await)
        }

        _ => Err(AppError::InvalidConfig(format!("Unknown command: {cmd}"))),
    }
}
