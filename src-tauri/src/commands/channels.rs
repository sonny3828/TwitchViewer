use chrono::Utc;
use tauri::{AppHandle, State};

use crate::error::{AppError, AppResult};
use crate::i18n;
use crate::models::config::{
    ChannelConfig, GiveawayConfig, SlotSelectionMode, WatchGoalConfig, WatchingConfig,
};
use crate::models::events::{LogAddedPayload, EVENT_LOG_ADDED, EVENT_STATE_CHANGED};
use crate::models::state::{
    AppState, CachedChannelState, ChannelRuntimeState, DropsAutoFarmState, LogCategory, LogEntry,
};
use crate::runtime::RuntimeContext;

pub(crate) async fn add_channel_core(
    ctx: &RuntimeContext,
    login: String,
) -> AppResult<ChannelConfig> {
    let state = ctx.state();
    let lang = state.lang();
    let clean = login.trim().trim_start_matches('@').to_lowercase();
    if clean.is_empty() {
        return Err(AppError::InvalidConfig(i18n::err_empty_channel_login(lang)));
    }

    let session = state
        .session
        .read()
        .await
        .clone()
        .ok_or_else(|| AppError::Auth(i18n::err_not_signed_in(lang)))?;

    {
        let cfg = state.config.read().await;
        if cfg
            .channels
            .iter()
            .any(|c| c.login.eq_ignore_ascii_case(&clean))
        {
            return Err(AppError::InvalidConfig(i18n::err_channel_already_exists(
                lang, &clean,
            )));
        }
    }

    let profile = state.gql.fetch_user_by_login(&session, &clean).await?;

    let new_channel = {
        let mut cfg = state.config.write().await;
        let priority = cfg.channels.len();
        let ch = ChannelConfig {
            login: profile.login.to_lowercase(),
            channel_id: profile.id.clone(),
            display_name: if profile.display_name.is_empty() {
                profile.login.clone()
            } else {
                profile.display_name.clone()
            },
            avatar_url: profile.avatar_url.clone(),
            priority,
            enabled: true,
            legacy_mode: None,
            giveaway_monitor: true,
            giveaway_auto_send: None,
            watch_goal: None,
        };
        cfg.channels.push(ch.clone());
        state.storage.save_config(&cfg)?;
        ch
    };

    let snapshots = state
        .gql
        .fetch_channels_batch(&session, &[new_channel.login.clone()])
        .await
        .unwrap_or_default();

    {
        let mut runtime = state.channels_runtime.write().await;
        let mut cache = state.cache.write().await;
        if let Some(snap) = snapshots.into_iter().next() {
            let now = Utc::now();
            runtime.insert(
                snap.channel_id.clone(),
                ChannelRuntimeState {
                    channel_id: snap.channel_id.clone(),
                    login: snap.login.clone(),
                    is_live: snap.is_live,
                    broadcast_id: snap.broadcast_id,
                    game_id: snap.game_id,
                    game_name: snap.game_name,
                    title: snap.title,
                    viewer_count: snap.viewer_count,
                    has_drops_tag: snap.has_drops_tag,
                    has_active_drops: false,
                    points_balance: snap.points_balance,
                    points_updated_at: snap.points_balance.map(|_| now),
                    available_claim_id: snap.available_claim_id,
                    ..Default::default()
                },
            );
            cache.channels.insert(
                snap.channel_id,
                CachedChannelState {
                    points_balance: snap.points_balance,
                    points_updated_at: snap.points_balance.map(|_| now),
                    last_seen_online_at: if snap.is_live { Some(now) } else { None },
                    ..Default::default()
                },
            );
            let _ = state.storage.save_state_cache(&cache);
        } else {
            runtime.insert(
                new_channel.channel_id.clone(),
                ChannelRuntimeState {
                    channel_id: new_channel.channel_id.clone(),
                    login: new_channel.login.clone(),
                    ..Default::default()
                },
            );
        }
    }

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: Some(new_channel.login.clone()),
        message: i18n::log_channel_added(lang, &new_channel.display_name),
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
    };
    state.push_log(entry.clone()).await;
    state.engine_notify.notify_one();

    ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(new_channel)
}

#[tauri::command]
pub async fn add_channel(
    app: AppHandle,
    _state: State<'_, AppState>,
    login: String,
) -> AppResult<ChannelConfig> {
    add_channel_core(&RuntimeContext::from_app(&app), login).await
}

pub(crate) async fn remove_channel_core(
    ctx: &RuntimeContext,
    channel_id: String,
) -> AppResult<()> {
    let state = ctx.state();
    let removed_login = {
        let mut cfg = state.config.write().await;
        let login = cfg
            .channels
            .iter()
            .find(|c| c.channel_id == channel_id)
            .map(|c| c.login.clone());
        if let Some(ref removed) = login {
            if cfg
                .watching
                .manual_slot_1
                .as_deref()
                .map(|s| s.eq_ignore_ascii_case(removed))
                .unwrap_or(false)
            {
                cfg.watching.manual_slot_1 = None;
            }
            if cfg
                .watching
                .manual_slot_2
                .as_deref()
                .map(|s| s.eq_ignore_ascii_case(removed))
                .unwrap_or(false)
            {
                cfg.watching.manual_slot_2 = None;
            }
        }
        cfg.channels.retain(|c| c.channel_id != channel_id);
        for (idx, ch) in cfg.channels.iter_mut().enumerate() {
            ch.priority = idx;
        }
        state.storage.save_config(&cfg)?;
        login
    };

    state.channels_runtime.write().await.remove(&channel_id);
    {
        let mut cache = state.cache.write().await;
        cache.channels.remove(&channel_id);
        let _ = state.storage.save_state_cache(&cache);
    }

    if let Some(login) = removed_login {
        let lang = state.lang();
        let entry = LogEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            category: LogCategory::System,
            channel_login: Some(login.clone()),
            message: i18n::log_channel_removed(lang, &login),
            giveaway_command: None,
            giveaway_auto_sent: None,
            is_debug: false,
        };
        state.push_log(entry.clone()).await;
        ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
    }

    crate::engine::sync_all_sockets_and_slots(ctx).await;
    Ok(())
}

#[tauri::command]
pub async fn remove_channel(
    app: AppHandle,
    _state: State<'_, AppState>,
    channel_id: String,
) -> AppResult<()> {
    remove_channel_core(&RuntimeContext::from_app(&app), channel_id).await
}

pub(crate) async fn reorder_channels_core(
    ctx: &RuntimeContext,
    ordered_channel_ids: Vec<String>,
) -> AppResult<Vec<ChannelConfig>> {
    let state = ctx.state();
    let updated = {
        let mut cfg = state.config.write().await;
        let mut reordered = Vec::with_capacity(cfg.channels.len());
        for id in &ordered_channel_ids {
            if let Some(pos) = cfg.channels.iter().position(|c| &c.channel_id == id) {
                reordered.push(cfg.channels.remove(pos));
            }
        }
        reordered.append(&mut cfg.channels);
        for (idx, ch) in reordered.iter_mut().enumerate() {
            ch.priority = idx;
        }
        cfg.channels = reordered.clone();
        state.storage.save_config(&cfg)?;
        reordered
    };

    crate::engine::sync_all_sockets_and_slots(ctx).await;
    Ok(updated)
}

#[tauri::command]
pub async fn reorder_channels(
    app: AppHandle,
    _state: State<'_, AppState>,
    ordered_channel_ids: Vec<String>,
) -> AppResult<Vec<ChannelConfig>> {
    reorder_channels_core(&RuntimeContext::from_app(&app), ordered_channel_ids).await
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn update_channel_settings_core(
    ctx: &RuntimeContext,
    channel_id: String,
    enabled: Option<bool>,
    giveaway_monitor: Option<bool>,
    giveaway_auto_send: Option<Option<bool>>,
    watch_goal: Option<Option<WatchGoalConfig>>,
    reset_watch_goal_progress: Option<bool>,
) -> AppResult<ChannelConfig> {
    let state = ctx.state();
    let lang = state.lang();
    let updated = {
        let mut cfg = state.config.write().await;
        let Some(pos) = cfg.channels.iter().position(|c| c.channel_id == channel_id) else {
            return Err(AppError::InvalidConfig(i18n::err_channel_not_found(lang)));
        };

        if let Some(v) = enabled {
            cfg.channels[pos].enabled = v;
            cfg.channels[pos].legacy_mode = None;
        }
        if let Some(v) = giveaway_monitor {
            cfg.channels[pos].giveaway_monitor = v;
        }
        if let Some(v) = giveaway_auto_send {
            cfg.channels[pos].giveaway_auto_send = v;
        }
        if let Some(v) = watch_goal {
            cfg.channels[pos].watch_goal = v;
        }

        let login = cfg.channels[pos].login.clone();
        if !cfg.channels[pos].is_enabled() {
            if cfg
                .watching
                .manual_slot_1
                .as_deref()
                .map(|s| s.eq_ignore_ascii_case(&login))
                .unwrap_or(false)
            {
                cfg.watching.manual_slot_1 = None;
            }
            if cfg
                .watching
                .manual_slot_2
                .as_deref()
                .map(|s| s.eq_ignore_ascii_case(&login))
                .unwrap_or(false)
            {
                cfg.watching.manual_slot_2 = None;
            }
        }

        let cloned = cfg.channels[pos].clone();
        state.storage.save_config(&cfg)?;
        cloned
    };

    if reset_watch_goal_progress.unwrap_or(false) {
        if let Some(rt) = state.channels_runtime.write().await.get_mut(&channel_id) {
            rt.watch_goal_accumulated_minutes = 0;
            rt.watch_goal_completed = false;
        }
        let mut cache = state.cache.write().await;
        if let Some(c) = cache.channels.get_mut(&channel_id) {
            c.watch_goal_accumulated_minutes = 0;
            c.watch_goal_completed = false;
        }
        let _ = state.storage.save_state_cache(&cache);
    }

    crate::engine::sync_all_sockets_and_slots(ctx).await;
    Ok(updated)
}

#[tauri::command]
pub async fn update_channel_settings(
    app: AppHandle,
    _state: State<'_, AppState>,
    channel_id: String,
    enabled: Option<bool>,
    giveaway_monitor: Option<bool>,
    giveaway_auto_send: Option<Option<bool>>,
    watch_goal: Option<Option<WatchGoalConfig>>,
    reset_watch_goal_progress: Option<bool>,
) -> AppResult<ChannelConfig> {
    update_channel_settings_core(
        &RuntimeContext::from_app(&app),
        channel_id,
        enabled,
        giveaway_monitor,
        giveaway_auto_send,
        watch_goal,
        reset_watch_goal_progress,
    )
    .await
}

pub(crate) async fn set_slot_selection_mode_core(
    ctx: &RuntimeContext,
    mode: SlotSelectionMode,
) -> AppResult<WatchingConfig> {
    let state = ctx.state();
    let cur_s1 = state.slot_1.read().await.clone();
    let cur_s2 = state.slot_2.read().await.clone();

    let updated = {
        let mut cfg = state.config.write().await;
        if mode == SlotSelectionMode::Manual
            && cfg.watching.slot_selection_mode != SlotSelectionMode::Manual
        {
            if cfg.watching.manual_slot_1.is_none() {
                cfg.watching.manual_slot_1 = cur_s1;
            }
            if cfg.watching.manual_slot_2.is_none() {
                cfg.watching.manual_slot_2 = cur_s2;
            }
        }
        cfg.watching.slot_selection_mode = mode;
        state.storage.save_config(&cfg)?;
        cfg.watching.clone()
    };

    crate::engine::sync_all_sockets_and_slots(ctx).await;
    Ok(updated)
}

#[tauri::command]
pub async fn set_slot_selection_mode(
    app: AppHandle,
    _state: State<'_, AppState>,
    mode: SlotSelectionMode,
) -> AppResult<WatchingConfig> {
    set_slot_selection_mode_core(&RuntimeContext::from_app(&app), mode).await
}

pub(crate) async fn assign_watching_slot_core(
    ctx: &RuntimeContext,
    slot: u8,
    channel_login: Option<String>,
) -> AppResult<WatchingConfig> {
    let state = ctx.state();
    let lang = state.lang();
    if slot != 1 && slot != 2 {
        return Err(AppError::InvalidConfig(i18n::err_invalid_slot(lang)));
    }

    let normalized = channel_login
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty());

    let cur_s1 = state.slot_1.read().await.clone();
    let cur_s2 = state.slot_2.read().await.clone();

    let updated = {
        let mut cfg = state.config.write().await;

        if cfg.watching.slot_selection_mode == SlotSelectionMode::Auto {
            cfg.watching.slot_selection_mode = SlotSelectionMode::Manual;
            cfg.watching.manual_slot_1 = cur_s1;
            cfg.watching.manual_slot_2 = cur_s2;
        }

        if let Some(ref target_login) = normalized {
            let Some(ch) = cfg
                .channels
                .iter_mut()
                .find(|c| c.login.eq_ignore_ascii_case(target_login))
            else {
                return Err(AppError::InvalidConfig(i18n::err_channel_not_found(lang)));
            };
            if !ch.is_enabled() {
                ch.enabled = true;
                ch.legacy_mode = None;
            }
            let exact = ch.login.to_lowercase();

            if slot == 1 {
                if cfg
                    .watching
                    .manual_slot_2
                    .as_deref()
                    .map(|s| s.eq_ignore_ascii_case(&exact))
                    .unwrap_or(false)
                {
                    cfg.watching.manual_slot_2 = None;
                }
                cfg.watching.manual_slot_1 = Some(exact);
            } else {
                if cfg
                    .watching
                    .manual_slot_1
                    .as_deref()
                    .map(|s| s.eq_ignore_ascii_case(&exact))
                    .unwrap_or(false)
                {
                    cfg.watching.manual_slot_1 = None;
                }
                cfg.watching.manual_slot_2 = Some(exact);
            }
        } else if slot == 1 {
            cfg.watching.manual_slot_1 = None;
        } else {
            cfg.watching.manual_slot_2 = None;
        }

        state.storage.save_config(&cfg)?;
        cfg.watching.clone()
    };

    crate::engine::sync_all_sockets_and_slots(ctx).await;
    if let Some(session) = state.session.read().await.clone() {
        let ctx_clone = ctx.clone();
        tokio::spawn(async move {
            crate::engine::refresh_drops_and_autoclaim(&ctx_clone, &session).await;
        });
    }
    Ok(updated)
}

#[tauri::command]
pub async fn assign_watching_slot(
    app: AppHandle,
    _state: State<'_, AppState>,
    slot: u8,
    channel_login: Option<String>,
) -> AppResult<WatchingConfig> {
    assign_watching_slot_core(&RuntimeContext::from_app(&app), slot, channel_login).await
}

pub(crate) async fn select_drops_focus_channel_core(
    ctx: &RuntimeContext,
    channel_login: String,
) -> AppResult<String> {
    let state = ctx.state();
    let lang = state.lang();
    let wanted = channel_login.trim().to_lowercase();
    let s1 = state.slot_1.read().await.clone();
    let s2 = state.slot_2.read().await.clone();

    let is_s1 = s1
        .as_deref()
        .map(|l| l.eq_ignore_ascii_case(&wanted))
        .unwrap_or(false);
    let is_s2 = s2
        .as_deref()
        .map(|l| l.eq_ignore_ascii_case(&wanted))
        .unwrap_or(false);

    if !is_s1 && !is_s2 {
        return Err(AppError::InvalidConfig(
            i18n::err_drops_channel_not_in_slot(lang, &wanted),
        ));
    }

    let exact = if is_s1 {
        s1.clone().unwrap_or_else(|| wanted.clone())
    } else {
        s2.clone().unwrap_or_else(|| wanted.clone())
    };
    let other = if is_s1 { s2.clone() } else { s1.clone() };

    {
        *state.selected_drops_channel.write().await = Some(exact.clone());
        *state.drops_conflict.write().await = false;
    }

    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::Drops,
        channel_login: Some(exact.clone()),
        message: i18n::log_drops_focus_selected(lang, &exact, other.as_deref()),
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
    };
    state.push_log(entry.clone()).await;
    ctx.emit_if_window_open(EVENT_LOG_ADDED, LogAddedPayload { entry });
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());

    let mut active_logins = vec![exact.clone()];
    if let Some(other_login) = other {
        active_logins.push(other_login);
    }
    let ctx_clone = ctx.clone();
    tokio::spawn(async move {
        crate::engine::run_hls_heartbeat_tick(&ctx_clone).await;
        crate::engine::send_immediate_spade_for_logins(&ctx_clone, active_logins).await;
    });

    Ok(exact)
}

#[tauri::command]
pub async fn select_drops_focus_channel(
    app: AppHandle,
    _state: State<'_, AppState>,
    channel_login: String,
) -> AppResult<String> {
    select_drops_focus_channel_core(&RuntimeContext::from_app(&app), channel_login).await
}

pub(crate) async fn update_watching_config_core(
    ctx: &RuntimeContext,
    mut watching: WatchingConfig,
) -> AppResult<WatchingConfig> {
    let state = ctx.state();
    watching.drops_catalog_api_key = watching
        .drops_catalog_api_key
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty());

    let api_key_changed = {
        let mut cfg = state.config.write().await;
        let changed = cfg.watching.drops_catalog_api_key != watching.drops_catalog_api_key;
        cfg.watching = watching.clone();
        state.storage.save_config(&cfg)?;
        changed
    };

    if api_key_changed {
        // Clear any previous 429 cooldown immediately when the user adds/changes their Drops Catalog API key.
        *state.public_catalog_backoff_until.write().await = None;
    }

    crate::engine::sync_all_sockets_and_slots(ctx).await;
    Ok(watching)
}

#[tauri::command]
pub async fn update_watching_config(
    app: AppHandle,
    _state: State<'_, AppState>,
    watching: WatchingConfig,
) -> AppResult<WatchingConfig> {
    update_watching_config_core(&RuntimeContext::from_app(&app), watching).await
}

pub(crate) async fn update_giveaway_config_core(
    ctx: &RuntimeContext,
    giveaways: GiveawayConfig,
) -> AppResult<GiveawayConfig> {
    let state = ctx.state();
    let mut cfg = state.config.write().await;
    cfg.giveaways = giveaways.clone();
    state.storage.save_config(&cfg)?;
    drop(cfg);

    state.engine_notify.notify_one();
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(giveaways)
}

#[tauri::command]
pub async fn update_giveaway_config(
    app: AppHandle,
    _state: State<'_, AppState>,
    giveaways: GiveawayConfig,
) -> AppResult<GiveawayConfig> {
    update_giveaway_config_core(&RuntimeContext::from_app(&app), giveaways).await
}

pub(crate) async fn refresh_all_channels_now_core(ctx: &RuntimeContext) -> AppResult<usize> {
    let state = ctx.state();
    let lang = state.lang();
    let session = state
        .session
        .read()
        .await
        .clone()
        .ok_or_else(|| AppError::Auth(i18n::err_not_signed_in(lang)))?;

    let logins: Vec<String> = state
        .config
        .read()
        .await
        .channels
        .iter()
        .map(|c| c.login.clone())
        .collect();

    if logins.is_empty() {
        return Ok(0);
    }

    let snapshots = state.gql.fetch_channels_batch(&session, &logins).await?;
    let count = snapshots.len();
    let now = Utc::now();

    {
        let mut runtime = state.channels_runtime.write().await;
        let mut cache = state.cache.write().await;

        for snap in snapshots {
            let entry = runtime
                .entry(snap.channel_id.clone())
                .or_insert_with(|| ChannelRuntimeState {
                    channel_id: snap.channel_id.clone(),
                    login: snap.login.clone(),
                    ..Default::default()
                });

            entry.is_live = snap.is_live;
            entry.broadcast_id = snap.broadcast_id;
            entry.game_id = snap.game_id;
            entry.game_name = snap.game_name;
            entry.title = snap.title;
            entry.viewer_count = snap.viewer_count;
            entry.has_drops_tag = snap.has_drops_tag;
            if !snap.is_live {
                entry.has_active_drops = false;
                entry.active_drop_campaign_id = None;
                entry.active_drop_campaign_name = None;
                entry.active_drop_is_account_connected = false;
                entry.active_drop_requires_account_link = false;
                entry.active_drop_account_link_url = None;
            }
            entry.available_claim_id = snap.available_claim_id;

            if let Some(bal) = snap.points_balance {
                if let Some(prev) = entry.points_balance {
                    if bal > prev {
                        entry.points_session_gain += bal - prev;
                    }
                }
                entry.points_balance = Some(bal);
                entry.points_updated_at = Some(now);
            }

            let c = cache.channels.entry(snap.channel_id).or_default();
            if snap.points_balance.is_some() {
                c.points_balance = snap.points_balance;
                c.points_updated_at = Some(now);
            }
            if snap.is_live {
                c.last_seen_online_at = Some(now);
            }
        }
        let _ = state.storage.save_state_cache(&cache);
    }

    state.engine_notify.notify_one();
    ctx.emit_if_window_open(EVENT_STATE_CHANGED, ());
    Ok(count)
}

#[tauri::command]
pub async fn refresh_all_channels_now(
    app: AppHandle,
    _state: State<'_, AppState>,
) -> AppResult<usize> {
    refresh_all_channels_now_core(&RuntimeContext::from_app(&app)).await
}

pub(crate) async fn refresh_drops_now_core(ctx: &RuntimeContext) -> AppResult<usize> {
    let state = ctx.state();
    let lang = state.lang();
    let session = state
        .session
        .read()
        .await
        .clone()
        .ok_or_else(|| AppError::Auth(i18n::err_not_signed_in(lang)))?;

    let count = crate::engine::refresh_drops_and_autoclaim_forced(ctx, &session).await;
    Ok(count)
}

#[tauri::command]
pub async fn refresh_drops_now(
    app: AppHandle,
    _state: State<'_, AppState>,
) -> AppResult<usize> {
    refresh_drops_now_core(&RuntimeContext::from_app(&app)).await
}

pub(crate) async fn claim_drop_now_core(
    ctx: &RuntimeContext,
    drop_instance_id: String,
) -> AppResult<bool> {
    let state = ctx.state();
    let lang = state.lang();
    let session = state
        .session
        .read()
        .await
        .clone()
        .ok_or_else(|| AppError::Auth(i18n::err_not_signed_in(lang)))?;

    let claimed = state
        .gql
        .claim_drop_reward(&session, &drop_instance_id)
        .await?;

    if claimed {
        let _ = crate::engine::refresh_drops_and_autoclaim(ctx, &session).await;
    }
    Ok(claimed)
}

#[tauri::command]
pub async fn claim_drop_now(
    app: AppHandle,
    _state: State<'_, AppState>,
    drop_instance_id: String,
) -> AppResult<bool> {
    claim_drop_now_core(&RuntimeContext::from_app(&app), drop_instance_id).await
}

pub(crate) async fn start_campaign_auto_farm_core(
    ctx: &RuntimeContext,
    campaign_id: String,
) -> AppResult<DropsAutoFarmState> {
    crate::engine::start_campaign_auto_farm_internal(ctx, &campaign_id).await
}

#[tauri::command]
pub async fn start_campaign_auto_farm(
    app: AppHandle,
    campaign_id: String,
) -> AppResult<DropsAutoFarmState> {
    start_campaign_auto_farm_core(&RuntimeContext::from_app(&app), campaign_id).await
}

pub(crate) async fn stop_campaign_auto_farm_core(ctx: &RuntimeContext) -> AppResult<()> {
    crate::engine::stop_campaign_auto_farm_internal(ctx, false).await
}

#[tauri::command]
pub async fn stop_campaign_auto_farm(app: AppHandle) -> AppResult<()> {
    stop_campaign_auto_farm_core(&RuntimeContext::from_app(&app)).await
}
