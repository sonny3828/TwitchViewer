use chrono::Utc;
use tauri::{AppHandle, State};

use crate::error::{AppError, AppResult};
use crate::i18n;
use crate::models::config::{ChannelConfig, GiveawayConfig, WatchGoalConfig, WatchingConfig};
use crate::models::events::{LogAddedPayload, EVENT_LOG_ADDED, EVENT_STATE_CHANGED};
use crate::models::state::{
    AppState, CachedChannelState, ChannelRuntimeState, LogCategory, LogEntry,
};
use crate::system::tray::emit_if_window_open;

#[tauri::command]
pub async fn add_channel(
    app: AppHandle,
    state: State<'_, AppState>,
    login: String,
) -> AppResult<ChannelConfig> {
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
            giveaway_monitor: true,
            giveaway_auto_send: None,
            watch_goal: None,
        };
        cfg.channels.push(ch.clone());
        state.storage.save_config(&cfg)?;
        ch
    };

    // Fetch initial live status + points balance immediately (even if offline!)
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
                    has_active_drops: snap.has_drops_tag,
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
    };
    state.push_log(entry.clone()).await;
    state.engine_notify.notify_one();

    emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(new_channel)
}

#[tauri::command]
pub async fn remove_channel(
    app: AppHandle,
    state: State<'_, AppState>,
    channel_id: String,
) -> AppResult<()> {
    let removed_login = {
        let mut cfg = state.config.write().await;
        let login = cfg
            .channels
            .iter()
            .find(|c| c.channel_id == channel_id)
            .map(|c| c.login.clone());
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
        };
        state.push_log(entry.clone()).await;
        emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    }

    state.engine_notify.notify_one();
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(())
}

#[tauri::command]
pub async fn reorder_channels(
    app: AppHandle,
    state: State<'_, AppState>,
    ordered_channel_ids: Vec<String>,
) -> AppResult<Vec<ChannelConfig>> {
    let updated = {
        let mut cfg = state.config.write().await;
        let mut reordered = Vec::with_capacity(cfg.channels.len());
        for id in &ordered_channel_ids {
            if let Some(pos) = cfg.channels.iter().position(|c| &c.channel_id == id) {
                reordered.push(cfg.channels.remove(pos));
            }
        }
        // Keep any remaining channels that weren't in the list at the end
        reordered.append(&mut cfg.channels);
        for (idx, ch) in reordered.iter_mut().enumerate() {
            ch.priority = idx;
        }
        cfg.channels = reordered.clone();
        state.storage.save_config(&cfg)?;
        reordered
    };

    state.engine_notify.notify_one();
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(updated)
}

#[tauri::command]
pub async fn update_channel_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    channel_id: String,
    enabled: Option<bool>,
    giveaway_monitor: Option<bool>,
    giveaway_auto_send: Option<Option<bool>>,
    watch_goal: Option<Option<WatchGoalConfig>>,
    reset_watch_goal_progress: Option<bool>,
) -> AppResult<ChannelConfig> {
    let lang = state.lang();
    let updated = {
        let mut cfg = state.config.write().await;
        let ch = cfg
            .channels
            .iter_mut()
            .find(|c| c.channel_id == channel_id)
            .ok_or_else(|| AppError::InvalidConfig(i18n::err_channel_not_found(lang)))?;

        if let Some(v) = enabled {
            ch.enabled = v;
        }
        if let Some(v) = giveaway_monitor {
            ch.giveaway_monitor = v;
        }
        if let Some(v) = giveaway_auto_send {
            ch.giveaway_auto_send = v;
        }
        if let Some(v) = watch_goal {
            ch.watch_goal = v;
        }
        let cloned = ch.clone();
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

    state.engine_notify.notify_one();
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(updated)
}

#[tauri::command]
pub async fn update_watching_config(
    app: AppHandle,
    state: State<'_, AppState>,
    watching: WatchingConfig,
) -> AppResult<WatchingConfig> {
    let mut cfg = state.config.write().await;
    cfg.watching = watching.clone();
    state.storage.save_config(&cfg)?;
    drop(cfg);

    state.engine_notify.notify_one();
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(watching)
}

#[tauri::command]
pub async fn update_giveaway_config(
    app: AppHandle,
    state: State<'_, AppState>,
    giveaways: GiveawayConfig,
) -> AppResult<GiveawayConfig> {
    let mut cfg = state.config.write().await;
    cfg.giveaways = giveaways.clone();
    state.storage.save_config(&cfg)?;
    drop(cfg);

    state.engine_notify.notify_one();
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(giveaways)
}

/// Immediately refreshes live status and channel points balances for ALL channels
/// (including offline channels) in batched GraphQL requests.
#[tauri::command]
pub async fn refresh_all_channels_now(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<usize> {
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
            entry.has_active_drops = snap.has_drops_tag;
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
    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
    Ok(count)
}

#[tauri::command]
pub async fn refresh_drops_now(
    app: AppHandle,
    state: State<'_, AppState>,
) -> AppResult<usize> {
    let lang = state.lang();
    let session = state
        .session
        .read()
        .await
        .clone()
        .ok_or_else(|| AppError::Auth(i18n::err_not_signed_in(lang)))?;

    let count = crate::engine::refresh_drops_and_autoclaim(&app, &session).await;
    Ok(count)
}

#[tauri::command]
pub async fn claim_drop_now(
    app: AppHandle,
    state: State<'_, AppState>,
    drop_instance_id: String,
) -> AppResult<bool> {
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
        let _ = crate::engine::refresh_drops_and_autoclaim(&app, &session).await;
    }
    Ok(claimed)
}
