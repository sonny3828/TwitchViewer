use chrono::Utc;
use tauri::{AppHandle, Manager};

use crate::i18n;
use crate::models::events::{LogAddedPayload, EVENT_LOG_ADDED, EVENT_STATE_CHANGED};
use crate::models::state::{AppState, ClaimedDropRecord, LogCategory, LogEntry};
use crate::storage::secrets::StoredSession;
use crate::system::notifications::send_clickable_url_toast;
use crate::system::tray::emit_if_window_open;

pub async fn claim_bonus_chest_if_enabled(
    app: &AppHandle,
    session: &StoredSession,
    channel_id: &str,
    claim_id: &str,
) {
    let state = app.state::<AppState>();
    let enabled = state.config.read().await.watching.auto_claim_bonus_chests;
    if !enabled {
        return;
    }
    let lang = state.lang();

    let channel_login = state
        .channels_runtime
        .read()
        .await
        .get(channel_id)
        .map(|c| c.login.clone())
        .unwrap_or_else(|| channel_id.to_string());

    match state
        .gql
        .claim_community_points(session, channel_id, claim_id)
        .await
    {
        Ok(new_balance) => {
            let now = Utc::now();
            {
                let mut runtime = state.channels_runtime.write().await;
                if let Some(rt) = runtime.get_mut(channel_id) {
                    rt.available_claim_id = None;
                    if let Some(bal) = new_balance {
                        let prev = rt.points_balance.unwrap_or(bal.saturating_sub(50));
                        let gain = bal.saturating_sub(prev);
                        rt.points_balance = Some(bal);
                        rt.points_session_gain += if gain > 0 { gain } else { 50 };
                        rt.points_updated_at = Some(now);
                    } else {
                        rt.points_session_gain += 50;
                    }
                }
            }
            if let Some(bal) = new_balance {
                let mut cache = state.cache.write().await;
                let c = cache.channels.entry(channel_id.to_string()).or_default();
                c.points_balance = Some(bal);
                c.points_updated_at = Some(now);
                let _ = state.storage.save_state_cache(&cache);
            }

            state
                .record_stat(|s| {
                    s.bonus_chests_claimed += 1;
                    s.points_earned += 50;
                })
                .await;

            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: now,
                category: LogCategory::Points,
                channel_login: Some(channel_login.clone()),
                message: i18n::log_bonus_claimed(lang, &channel_login),
                giveaway_command: None,
                giveaway_auto_sent: None,
            };
            state.push_log(entry.clone()).await;
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        Err(err) => {
            tracing::warn!("Bonus chest claim failed for {channel_login}: {err}");
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: Some(channel_login.clone()),
                message: i18n::log_bonus_failed(lang, &channel_login, &err.to_string()),
                giveaway_command: None,
                giveaway_auto_sent: None,
            };
            state.push_log(entry.clone()).await;
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
        }
    }
}

pub async fn claim_ready_drops_if_enabled(app: &AppHandle, session: &StoredSession) {
    let state = app.state::<AppState>();
    let auto_claim = state.config.read().await.watching.auto_claim_drops;
    if !auto_claim {
        return;
    }
    let lang = state.lang();

    let claimable: Vec<_> = state
        .drops
        .read()
        .await
        .iter()
        .filter(|d| {
            !d.is_claimed
                && d.required_minutes > 0
                && d.current_minutes >= d.required_minutes
                && d.drop_instance_id.is_some()
        })
        .cloned()
        .collect();

    for drop in claimable {
        let Some(ref instance_id) = drop.drop_instance_id else {
            continue;
        };
        match state.gql.claim_drop_reward(session, instance_id).await {
            Ok(true) => {
                let now = Utc::now();
                {
                    let mut drops = state.drops.write().await;
                    if let Some(d) = drops.iter_mut().find(|x| x.drop_id == drop.drop_id) {
                        d.is_claimed = true;
                    }
                }
                {
                    let mut cache = state.cache.write().await;
                    if !cache
                        .claimed_drops_history
                        .iter()
                        .any(|r| r.drop_id == drop.drop_id)
                    {
                        cache.claimed_drops_history.insert(
                            0,
                            ClaimedDropRecord {
                                drop_id: drop.drop_id.clone(),
                                campaign_name: drop.campaign_name.clone(),
                                benefit_name: drop.benefit_name.clone(),
                                game_name: drop.game_name.clone(),
                                claimed_at: now,
                            },
                        );
                        cache.claimed_drops_history.truncate(200);
                        let _ = state.storage.save_state_cache(&cache);
                    }
                }
                state.record_stat(|s| s.drops_claimed += 1).await;

                let msg = i18n::log_drop_claimed(lang, &drop.benefit_name, &drop.game_name);
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: now,
                    category: LogCategory::Drops,
                    channel_login: None,
                    message: msg.clone(),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                };
                state.push_log(entry.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                emit_if_window_open(app, EVENT_STATE_CHANGED, ());

                let notify_enabled = state.config.read().await.giveaways.windows_notifications;
                if notify_enabled {
                    let _ = send_clickable_url_toast(
                        i18n::toast_drop_claimed_title(lang),
                        &msg,
                        Some("https://www.twitch.tv/drops/inventory"),
                        Some(i18n::toast_open_inventory(lang)),
                    );
                }
            }
            Ok(false) => {}
            Err(err) => {
                tracing::warn!("Drop claim failed for {}: {}", drop.benefit_name, err);
            }
        }
    }
}

pub async fn handle_raid_if_enabled(
    app: &AppHandle,
    session: &StoredSession,
    channel_id: &str,
    raid_id: &str,
    target_login: &str,
) {
    let state = app.state::<AppState>();
    if !state.config.read().await.watching.auto_join_raids {
        return;
    }

    let is_watching = state
        .channels_runtime
        .read()
        .await
        .get(channel_id)
        .map(|c| c.is_watching)
        .unwrap_or(false);
    if !is_watching {
        return;
    }

    if let Ok(()) = state.gql.join_raid(session, raid_id).await {
        let lang = state.lang();
        let entry = LogEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            category: LogCategory::Points,
            channel_login: Some(target_login.to_string()),
            message: i18n::log_raid_joined(lang, target_login),
            giveaway_command: None,
            giveaway_auto_sent: None,
        };
        state.push_log(entry.clone()).await;
        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    }
}

pub async fn handle_moment_if_enabled(
    app: &AppHandle,
    session: &StoredSession,
    channel_id: &str,
    moment_id: &str,
) {
    let state = app.state::<AppState>();
    if !state.config.read().await.watching.auto_claim_moments {
        return;
    }

    let channel_login = state
        .channels_runtime
        .read()
        .await
        .get(channel_id)
        .map(|c| c.login.clone())
        .unwrap_or_else(|| channel_id.to_string());

    if let Ok(()) = state.gql.claim_moment(session, moment_id).await {
        let lang = state.lang();
        let entry = LogEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            category: LogCategory::Points,
            channel_login: Some(channel_login.clone()),
            message: i18n::log_moment_claimed(lang, &channel_login),
            giveaway_command: None,
            giveaway_auto_sent: None,
        };
        state.push_log(entry.clone()).await;
        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    }
}
