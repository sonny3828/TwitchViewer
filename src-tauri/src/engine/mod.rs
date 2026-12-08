pub mod automation;
pub mod giveaway;
pub mod scheduler;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use tokio::sync::{mpsc, Mutex};

use crate::discord_webhook::{detect_chat_mention, DiscordDispatchEvent, DiscordEventSource};
use crate::engine::automation::{
    claim_bonus_chest_if_enabled, claim_ready_drops_if_enabled, handle_moment_if_enabled,
    handle_raid_if_enabled,
};
use crate::engine::giveaway::{compute_jitter_ms, GiveawayDetector};
use crate::engine::scheduler::{
    compute_spade_focus, evaluate_channel_drop_eligibility, resolve_drops_conflict,
    select_irc_presence_channels, select_watching_slots, WatchingSlotAllocation,
    WATCH_STREAK_LOAN_MINUTES,
};
use crate::error::{AppError, AppResult};
use crate::i18n;
use crate::models::config::{SlotSelectionMode, WatchGoalAction, WebhookEventType};
use crate::models::events::{LogAddedPayload, EVENT_LOG_ADDED, EVENT_STATE_CHANGED};
use crate::models::state::{
    AppState, ChannelRuntimeState, DropsAutoFarmState, GiveawayRecord, LogCategory, LogEntry,
    MAX_RECENT_GIVEAWAYS,
};
use crate::runtime::{emit_if_window_open, refresh_tray_state, RuntimeContext};
use crate::storage::secrets::StoredSession;
use crate::system::notifications::{send_clickable_url_toast, send_giveaway_toast};
use crate::twitch::constants::CLIENT_ID_DEVICE_TV;
use crate::twitch::gql::{merge_drop_progress_items, ActiveDropCampaign};
use crate::twitch::hls::{self, HlsHeartbeatError, HlsSession};
use crate::twitch::irc::{spawn_irc_client, IrcCommand, IrcEvent};
use crate::twitch::realtime::{spawn_hermes_client, RealtimeCommand, RealtimeEvent};
use crate::twitch::spade::SpadeMinuteWatchedParams;

/// Spawns the complete background automation engine:
/// - Twitch Hermes real-time WebSocket
/// - Single multiplexed IRC chat WebSocket + sliding-window Giveaway detector
/// - Batched GraphQL status & offline points sync
/// - 60s Spade `minute-watched` heartbeats & multi-channel slot scheduler
/// - Auto-claim for bonus chests (+50), Twitch Drops, Raids, and Moments
pub async fn spawn_background_engine(app: RuntimeContext) {
    let (hermes_cmd_tx, hermes_cmd_rx) = mpsc::channel::<RealtimeCommand>(64);
    let (hermes_ev_tx, mut hermes_ev_rx) = mpsc::channel::<RealtimeEvent>(128);
    let (irc_cmd_tx, irc_cmd_rx) = mpsc::channel::<IrcCommand>(128);
    let (irc_ev_tx, mut irc_ev_rx) = mpsc::channel::<IrcEvent>(512);
    let (gql_err_tx, mut gql_err_rx) = mpsc::unbounded_channel::<(String, String)>();

    spawn_hermes_client(hermes_cmd_rx, hermes_ev_tx);
    spawn_irc_client(irc_cmd_rx, irc_ev_tx);

    // Register socket command channels & global GQL error interceptor before launching main loop.
    {
        let state = app.state();
        *state.hermes_cmd_tx.write().await = Some(hermes_cmd_tx.clone());
        *state.irc_cmd_tx.write().await = Some(irc_cmd_tx.clone());
        state.gql.set_error_sink(gql_err_tx).await;
    }

    tokio::spawn(async move {
        let detector = Arc::new(Mutex::new(GiveawayDetector::new()));
        // 1s lightweight cadence check; network heartbeats fire strictly per-slot every 60s (staggered 15s between slots)
        let mut spade_tick = tokio::time::interval(Duration::from_secs(1));
        spade_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // 20s lightweight Usher HLS video-chunk HEAD loop (exact TwitchDropsMiner WATCH_INTERVAL, 0 video bytes)
        let mut hls_tick = tokio::time::interval(Duration::from_secs(20));
        hls_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // 60s DropCurrentSessionContext live check on the single Drops-focused slot
        let mut drops_session_tick = tokio::time::interval(Duration::from_secs(60));
        drops_session_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut bonus_fallback_tick = tokio::time::interval(Duration::from_secs(150));
        let mut poll_tick = tokio::time::interval(Duration::from_secs(30));
        // 2-minute Drops inventory & campaigns sync (Android Client-Id) + Auto-Claim
        let mut drops_tick = tokio::time::interval(Duration::from_secs(120));
        // 3-minute official Twitch `channel.chatters` presence self-check & auto-rejoin
        let mut irc_chatters_tick = tokio::time::interval(Duration::from_secs(180));
        irc_chatters_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut prune_tick = tokio::time::interval(Duration::from_secs(30));

        // Skip immediate bursts on startup
        spade_tick.reset();
        hls_tick.reset();
        drops_session_tick.reset();
        bonus_fallback_tick.reset();
        drops_tick.reset();
        irc_chatters_tick.reset();

        let mut last_full_gql_sync = Instant::now() - Duration::from_secs(3600);
        let mut last_live_sync = Instant::now() - Duration::from_secs(3600);
        let mut last_drops_sync = Instant::now() - Duration::from_secs(3600);

        let notify = app.state().engine_notify.clone();

        loop {
            tokio::select! {
                _ = notify.notified() => {
                    sync_all_sockets_and_slots(&app).await;
                    // Also trigger an immediate GQL + Drops sync if we just logged in or added channels
                    if last_live_sync.elapsed() > Duration::from_secs(5) {
                        if let Some(session) = app.state().session.read().await.clone() {
                            run_batched_gql_sync(&app, &session, true).await;
                            last_live_sync = Instant::now();
                            last_full_gql_sync = Instant::now();
                            if last_drops_sync.elapsed() > Duration::from_secs(60) {
                                refresh_drops_and_autoclaim(&app, &session).await;
                                last_drops_sync = Instant::now();
                            }
                        }
                    }
                }

                _ = spade_tick.tick() => {
                    run_spade_heartbeat_tick(&app).await;
                }

                _ = hls_tick.tick() => {
                    run_hls_heartbeat_tick(&app).await;
                }

                _ = drops_session_tick.tick() => {
                    if run_drop_current_session_check(&app, false).await {
                        if let Some(session) = app.state().session.read().await.clone() {
                            refresh_drops_and_autoclaim(&app, &session).await;
                        }
                    }
                    check_auto_farm_health(&app).await;
                }

                _ = bonus_fallback_tick.tick() => {
                    run_active_bonus_chest_fallback(&app).await;
                }

                _ = poll_tick.tick() => {
                    let state = app.state();
                    let session = state.session.read().await.clone();
                    if let Some(session) = session {
                        let (live_poll_secs, offline_pts_secs) = {
                            let cfg = state.config.read().await;
                            (
                                cfg.watching.live_status_fallback_poll_secs.max(30),
                                cfg.watching.offline_points_refresh_secs.max(60),
                            )
                        };
                        let need_full_offline = last_full_gql_sync.elapsed() >= Duration::from_secs(offline_pts_secs);
                        let need_live = last_live_sync.elapsed() >= Duration::from_secs(live_poll_secs);

                        if need_full_offline || need_live {
                            run_batched_gql_sync(&app, &session, need_full_offline).await;
                            last_live_sync = Instant::now();
                            if need_full_offline {
                                last_full_gql_sync = Instant::now();
                            }
                        }
                    }
                }

                _ = drops_tick.tick() => {
                    let session = app.state().session.read().await.clone();
                    if let Some(session) = session {
                        refresh_drops_and_autoclaim(&app, &session).await;
                        last_drops_sync = Instant::now();
                    }
                }

                _ = irc_chatters_tick.tick() => {
                    run_irc_chatters_presence_check(&app).await;
                }

                _ = prune_tick.tick() => {
                    let win_secs = app.state().config.read().await.giveaways.window_seconds;
                    detector.lock().await.prune_stale(win_secs, Instant::now());
                }

                Some(rt_ev) = hermes_ev_rx.recv() => {
                    handle_hermes_event(&app, rt_ev).await;
                }

                Some(irc_ev) = irc_ev_rx.recv() => {
                    handle_irc_event(&app, &detector, &irc_cmd_tx, irc_ev).await;
                }

                Some((op_name, detail)) = gql_err_rx.recv() => {
                    let state = app.state();
                    let lang = state.lang();
                    let entry = LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::Error,
                        channel_login: None,
                        message: i18n::log_gql_http200_error(lang, &op_name, &detail),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: false,
                    };
                    if state.push_log(entry.clone()).await {
                        emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                    }
                }
            }
        }
    });
}

async fn run_batched_gql_sync(
    app: &RuntimeContext,
    session: &StoredSession,
    include_offline_channels: bool,
) {
    let state = app.state();
    let mut logins: Vec<String> = {
        let cfg = state.config.read().await;
        let rt = state.channels_runtime.read().await;
        cfg.channels
            .iter()
            .filter(|c| {
                include_offline_channels
                    || rt.get(&c.channel_id).map(|r| r.is_live).unwrap_or(true)
            })
            .map(|c| c.login.clone())
            .collect()
    };
    if let Some(af_login) = state.auto_farm.read().await.channel_login.clone() {
        if !logins.iter().any(|l| l.eq_ignore_ascii_case(&af_login)) {
            logins.push(af_login);
        }
    }

    if logins.is_empty() {
        sync_all_sockets_and_slots(app).await;
        return;
    }

    match state.gql.fetch_channels_batch(session, &logins).await {
        Ok(snapshots) => {
            let lang = state.lang();
            let now = Utc::now();
            let mut pending_claims: Vec<(String, String)> = Vec::new();
            let mut status_logs: Vec<LogEntry> = Vec::new();
            let mut any_game_or_live_changed = false;

            {
                let mut runtime = state.channels_runtime.write().await;
                let mut cache = state.cache.write().await;

                for snap in snapshots {
                    let prev_live = runtime
                        .get(&snap.channel_id)
                        .map(|r| r.is_live)
                        .unwrap_or(false);
                    let prev_game = runtime
                        .get(&snap.channel_id)
                        .and_then(|r| r.game_id.clone());

                    let entry = runtime
                        .entry(snap.channel_id.clone())
                        .or_insert_with(|| ChannelRuntimeState {
                            channel_id: snap.channel_id.clone(),
                            login: snap.login.clone(),
                            ..Default::default()
                        });

                    if snap.is_live != prev_live || (snap.is_live && prev_game != snap.game_id) {
                        any_game_or_live_changed = true;
                    }

                    if snap.is_live != prev_live {
                        status_logs.push(LogEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            timestamp: now,
                            category: LogCategory::LiveStatus,
                            channel_login: Some(snap.login.clone()),
                            message: if snap.is_live {
                                i18n::log_stream_online(
                                    lang,
                                    &snap.display_name,
                                    snap.game_name.as_deref(),
                                )
                            } else {
                                i18n::log_stream_offline(lang, &snap.display_name, false)
                            },
                            giveaway_command: None,
                            giveaway_auto_sent: None,
                            is_debug: false,
                        });
                        let mut d_ev = DiscordDispatchEvent::new(
                            if snap.is_live {
                                WebhookEventType::ChannelOnline
                            } else {
                                WebhookEventType::ChannelOffline
                            },
                            DiscordEventSource::MainChannel,
                        );
                        d_ev.channel_login = Some(snap.login.clone());
                        d_ev.game_name = snap.game_name.clone();
                        d_ev.stream_title = snap.title.clone();
                        d_ev.viewer_count = snap.viewer_count;
                        state.dispatch_discord(d_ev);
                    }

                    // Reset Watch Streak & watch timer if a new broadcast session started or stream went offline.
                    // Keep `irc_since` armed if the authenticated IRC socket is already joined in this room!
                    if !snap.is_live || entry.broadcast_id != snap.broadcast_id {
                        entry.watch_streak_watched_minutes = 0;
                        entry.watch_streak_loan_active = false;
                        entry.watching_since = None;
                        entry.watching_accumulated_secs = 0;
                        if entry.irc_joined {
                            entry.irc_since = Some(now.timestamp());
                        } else {
                            entry.irc_since = None;
                        }
                        entry.irc_accumulated_secs = 0;
                    }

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
                    entry.available_claim_id = snap.available_claim_id.clone();
                    entry.is_subscribed = snap.is_subscribed;
                    entry.sub_tier = snap.sub_tier;

                    if let Some(claim_id) = snap.available_claim_id {
                        pending_claims.push((snap.channel_id.clone(), claim_id));
                    }

                    if let Some(bal) = snap.points_balance {
                        if let Some(prev) = entry.points_balance {
                            if bal > prev {
                                let delta = bal - prev;
                                entry.points_session_gain += delta;
                                status_logs.push(LogEntry {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    timestamp: now,
                                    category: LogCategory::Points,
                                    channel_login: Some(snap.login.clone()),
                                    message: i18n::log_points_gql_delta(lang, &snap.login, delta, bal),
                                    giveaway_command: None,
                                    giveaway_auto_sent: None,
                                    is_debug: false,
                                });
                            }
                        }
                        entry.points_balance = Some(bal);
                        entry.points_updated_at = Some(now);
                    }

                    let c = cache.channels.entry(snap.channel_id).or_default();
                    c.is_subscribed = snap.is_subscribed;
                    c.sub_tier = snap.sub_tier;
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

            for log in status_logs {
                state.push_log(log.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry: log });
            }

            for (ch_id, claim_id) in pending_claims {
                claim_bonus_chest_if_enabled(app, session, &ch_id, &claim_id).await;
            }

            sync_all_sockets_and_slots(app).await;
            if any_game_or_live_changed {
                let app_clone = app.clone();
                let sess_clone = session.clone();
                tokio::spawn(async move {
                    refresh_drops_and_autoclaim(&app_clone, &sess_clone).await;
                });
                let app_af = app.clone();
                tokio::spawn(async move {
                    check_auto_farm_health(&app_af).await;
                });
            }
        }
        Err(err) => {
            let lang = state.lang();
            tracing::warn!("Batched GQL sync failed: {err}");
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: None,
                message: i18n::log_gql_sync_error(lang, &err.to_string()),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            state.push_log(entry.clone()).await;
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
        }
    }
}

pub async fn refresh_drops_and_autoclaim(app: &RuntimeContext, session: &StoredSession) -> usize {
    refresh_drops_and_autoclaim_with_force(app, session, false).await
}

pub async fn refresh_drops_and_autoclaim_forced(
    app: &RuntimeContext,
    session: &StoredSession,
) -> usize {
    refresh_drops_and_autoclaim_with_force(app, session, true).await
}

pub async fn refresh_drops_and_autoclaim_with_force(
    app: &RuntimeContext,
    session: &StoredSession,
    force: bool,
) -> usize {
    let state = app.state();

    // Single-flight + 10s cooldown guard prevents multiple back-to-back calls to
    // ViewerDropsDashboard/Inventory in the same second (manual Refresh bypasses cooldown).
    let mut refresh_guard = state.drops_refresh_guard.lock().await;
    if !force {
        if let Some(last_at) = *refresh_guard {
            if last_at.elapsed() < Duration::from_secs(10) {
                return state.drops.read().await.len();
            }
        }
    }
    *refresh_guard = Some(Instant::now());

    let lang = state.lang();

    let (monitored_channel_ids, monitored_game_ids, live_channel_ids) = {
        let cfg = state.config.read().await;
        let rt = state.channels_runtime.read().await;
        let mut ch_ids = HashSet::new();
        let mut game_ids = HashSet::new();
        let mut live_ids = Vec::new();
        for ch in &cfg.channels {
            if !ch.is_enabled() {
                continue;
            }
            ch_ids.insert(ch.channel_id.clone());
            if let Some(r) = rt.get(&ch.channel_id) {
                if r.is_live {
                    live_ids.push(ch.channel_id.clone());
                    if let Some(ref gid) = r.game_id {
                        if !gid.trim().is_empty() && gid != "0" {
                            game_ids.insert(gid.clone());
                        }
                    }
                }
            }
        }
        (ch_ids, game_ids, live_ids)
    };

    let mut error_logs: Vec<LogEntry> = Vec::new();

    let (inventory_drops, claimed_benefits) = match state.gql.fetch_drops_inventory(session).await {
        Ok(inv) => (inv.in_progress_drops, inv.claimed_benefits),
        Err(err) => {
            tracing::warn!("Drops Inventory GraphQL error: {err}");
            error_logs.push(LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: None,
                message: i18n::log_drops_gql_error(lang, "Inventory", &err.to_string()),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            });
            (Vec::new(), HashMap::new())
        }
    };

    let mut dashboard_gql_err: Option<String> = None;
    let mut dashboard_empty_trace: Option<String> = None;
    let (mut dashboard_campaigns, mut dashboard_drops) =
        match state.gql.fetch_active_drop_campaigns(session).await {
            Ok(outcome) => {
                if !outcome.campaigns.is_empty() {
                    state.warned_empty_dashboard.store(false, Ordering::Relaxed);
                    if state.is_debug_mode() {
                        let source = outcome
                            .winning_source
                            .as_deref()
                            .unwrap_or("ViewerDropsDashboard");
                        error_logs.push(LogEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            timestamp: Utc::now(),
                            category: LogCategory::Drops,
                            channel_login: None,
                            message: i18n::log_drops_dashboard_debug(
                                lang,
                                source,
                                outcome.campaigns.len(),
                                &outcome.diagnostic_trace,
                            ),
                            giveaway_command: None,
                            giveaway_auto_sent: None,
                            is_debug: true,
                        });
                    }
                    (outcome.campaigns, outcome.drops)
                } else {
                    dashboard_empty_trace = Some(outcome.diagnostic_trace);
                    (Vec::new(), Vec::new())
                }
            }
            Err(err) => {
                tracing::warn!("ViewerDropsDashboard GraphQL error: {err}");
                dashboard_gql_err = Some(err.to_string());
                (Vec::new(), Vec::new())
            }
        };

    // Fallback to the cookie-less, token-free public Drops catalog when Twitch restricts
    // `ViewerDropsDashboard` on the active OAuth Client-ID (e.g. Smart TV Device Code Flow
    // returning `dropCampaigns: null` or Web returning `IntegrityCheckFailed` on VPS IPs).
    // Persisted in `state_cache.json` and guarded by a strict 429 cooldown so restarts/refreshes
    // never hammer the free 5-minute IP rate limit.
    let mut used_public_catalog = false;
    if dashboard_campaigns.is_empty() {
        let catalog_api_key = state
            .config
            .read()
            .await
            .watching
            .drops_catalog_api_key
            .clone()
            .filter(|k| !k.trim().is_empty());
        let has_api_key = catalog_api_key.is_some();

        let fresh_ttl = if has_api_key {
            if force {
                Duration::from_secs(90)
            } else {
                Duration::from_secs(300)
            }
        } else if force {
            Duration::from_secs(360)
        } else {
            Duration::from_secs(600)
        };

        let cached_opt = {
            let guard = state.cached_public_catalog.read().await;
            guard.0.and_then(|ts| {
                if !guard.1.is_empty() && ts.elapsed() < fresh_ttl {
                    Some((guard.1.clone(), guard.2.clone()))
                } else {
                    None
                }
            })
        };

        let backoff_remaining_secs = {
            let guard = state.public_catalog_backoff_until.read().await;
            guard.and_then(|until| {
                let now = Instant::now();
                if until > now {
                    Some((until - now).as_secs().max(1))
                } else {
                    None
                }
            })
        };

        if let Some((cat_camps, cat_drops)) = cached_opt {
            state.warned_empty_dashboard.store(false, Ordering::Relaxed);
            if state.is_debug_mode() {
                error_logs.push(LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Drops,
                    channel_login: None,
                    message: i18n::log_drops_public_catalog_fallback(lang, cat_camps.len(), true),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: true,
                });
            }
            dashboard_campaigns = cat_camps;
            dashboard_drops = cat_drops;
            used_public_catalog = true;
        } else if let Some(wait_secs) = backoff_remaining_secs {
            // Respect active HTTP 429 cooldown: reuse stale cache (up to 12h) or wait silently
            let stale_grace = {
                let guard = state.cached_public_catalog.read().await;
                guard.0.and_then(|ts| {
                    if !guard.1.is_empty() && ts.elapsed() < Duration::from_secs(12 * 3600) {
                        Some((guard.1.clone(), guard.2.clone()))
                    } else {
                        None
                    }
                })
            };
            if let Some((cat_camps, cat_drops)) = stale_grace {
                dashboard_campaigns = cat_camps;
                dashboard_drops = cat_drops;
                used_public_catalog = true;
            } else if force {
                error_logs.push(LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Drops,
                    channel_login: None,
                    message: i18n::log_drops_public_catalog_rate_limited(
                        lang,
                        wait_secs,
                        has_api_key,
                    ),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                });
            }
        } else {
            match state
                .gql
                .fetch_public_drops_catalog(catalog_api_key.as_deref())
                .await
            {
                Ok((cat_camps, cat_drops)) if !cat_camps.is_empty() => {
                    *state.public_catalog_backoff_until.write().await = None;
                    *state.cached_public_catalog.write().await = (
                        Some(Instant::now()),
                        cat_camps.clone(),
                        cat_drops.clone(),
                    );
                    // Persist to state_cache.json so restarts/updates reuse the catalog cleanly
                    {
                        let mut cache = state.cache.write().await;
                        cache.cached_public_drops_at = Some(Utc::now());
                        cache.cached_public_drops_campaigns = cat_camps.clone();
                        cache.cached_public_drops_items = cat_drops.clone();
                        let _ = state.storage.save_state_cache(&cache);
                    }
                    state.warned_empty_dashboard.store(false, Ordering::Relaxed);
                    if state.is_debug_mode() {
                        error_logs.push(LogEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            timestamp: Utc::now(),
                            category: LogCategory::Drops,
                            channel_login: None,
                            message: i18n::log_drops_public_catalog_fallback(
                                lang,
                                cat_camps.len(),
                                false,
                            ),
                            giveaway_command: None,
                            giveaway_auto_sent: None,
                            is_debug: true,
                        });
                    }
                    dashboard_campaigns = cat_camps;
                    dashboard_drops = cat_drops;
                    used_public_catalog = true;
                }
                Ok(_) => {
                    *state.public_catalog_backoff_until.write().await =
                        Some(Instant::now() + Duration::from_secs(180));
                    if let Some(ref trace) = dashboard_empty_trace {
                        let already_warned = state
                            .warned_empty_dashboard
                            .swap(true, Ordering::Relaxed);
                        if force || !already_warned || state.is_debug_mode() {
                            error_logs.push(LogEntry {
                                id: uuid::Uuid::new_v4().to_string(),
                                timestamp: Utc::now(),
                                category: LogCategory::Drops,
                                channel_login: None,
                                message: i18n::log_drops_dashboard_empty_diag(
                                    lang,
                                    &session.client_id,
                                    trace,
                                ),
                                giveaway_command: None,
                                giveaway_auto_sent: None,
                                is_debug: false,
                            });
                        }
                    }
                }
                Err(cat_err) => {
                    let is_rate_limited = cat_err.status == Some(429);
                    let cooldown_secs = cat_err.retry_after_secs.unwrap_or_else(|| {
                        if is_rate_limited {
                            if has_api_key {
                                65
                            } else {
                                315
                            }
                        } else {
                            120
                        }
                    });
                    *state.public_catalog_backoff_until.write().await =
                        Some(Instant::now() + Duration::from_secs(cooldown_secs));

                    // If the API temporarily rate-limits (HTTP 429) or fails, gracefully reuse
                    // any cached snapshot younger than 12 hours before surfacing a message.
                    let stale_grace = {
                        let guard = state.cached_public_catalog.read().await;
                        guard.0.and_then(|ts| {
                            if !guard.1.is_empty() && ts.elapsed() < Duration::from_secs(12 * 3600)
                            {
                                Some((guard.1.clone(), guard.2.clone()))
                            } else {
                                None
                            }
                        })
                    };
                    if let Some((cat_camps, cat_drops)) = stale_grace {
                        dashboard_campaigns = cat_camps;
                        dashboard_drops = cat_drops;
                        used_public_catalog = true;
                    } else if is_rate_limited {
                        error_logs.push(LogEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            timestamp: Utc::now(),
                            category: LogCategory::Drops,
                            channel_login: None,
                            message: i18n::log_drops_public_catalog_rate_limited(
                                lang,
                                cooldown_secs,
                                has_api_key,
                            ),
                            giveaway_command: None,
                            giveaway_auto_sent: None,
                            is_debug: false,
                        });
                    } else {
                        error_logs.push(LogEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            timestamp: Utc::now(),
                            category: LogCategory::Error,
                            channel_login: None,
                            message: i18n::log_drops_public_catalog_error(lang, &cat_err.message),
                            giveaway_command: None,
                            giveaway_auto_sent: None,
                            is_debug: false,
                        });
                        if state.is_debug_mode() {
                            if let Some(ref err_msg) = dashboard_gql_err {
                                error_logs.push(LogEntry {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    timestamp: Utc::now(),
                                    category: LogCategory::Error,
                                    channel_login: None,
                                    message: i18n::log_drops_gql_error(
                                        lang,
                                        "ViewerDropsDashboard",
                                        err_msg,
                                    ),
                                    giveaway_command: None,
                                    giveaway_auto_sent: None,
                                    is_debug: true,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // Enrich ALL ACTIVE campaigns returned by ViewerDropsDashboard that do not yet include
    // `timeBasedDrops`, using batched `DropCampaignDetails` (20 campaigns per POST) + a 10-min cache.
    let camps_with_drops: HashSet<String> = dashboard_drops
        .iter()
        .map(|d| d.campaign_id.clone())
        .collect();
    let missing_detail_ids: Vec<String> = dashboard_campaigns
        .iter()
        .filter(|c| !c.id.is_empty() && !camps_with_drops.contains(&c.id))
        .map(|c| c.id.clone())
        .collect();

    if !used_public_catalog && !missing_detail_ids.is_empty() {
        let mut cached_camps = Vec::new();
        let mut cached_drops = Vec::new();
        let mut ids_to_fetch = missing_detail_ids.clone();

        if !force {
            let cache_guard = state.cached_campaign_details.read().await;
            if let Some(ts) = cache_guard.0 {
                if ts.elapsed() < Duration::from_secs(600) {
                    let cached_id_set: HashSet<&str> =
                        cache_guard.1.iter().map(|c| c.id.as_str()).collect();
                    ids_to_fetch.retain(|id| !cached_id_set.contains(id.as_str()));
                    cached_camps = cache_guard.1.clone();
                    cached_drops = cache_guard.2.clone();
                }
            }
        }

        if !ids_to_fetch.is_empty() {
            match state
                .gql
                .fetch_drop_campaign_details_batch(session, &ids_to_fetch)
                .await
            {
                Ok((extra_camps, extra_drops)) => {
                    if !extra_drops.is_empty() {
                        if force || cached_camps.is_empty() {
                            *state.cached_campaign_details.write().await = (
                                Some(Instant::now()),
                                extra_camps.clone(),
                                extra_drops.clone(),
                            );
                        } else {
                            let mut guard = state.cached_campaign_details.write().await;
                            guard.0 = Some(Instant::now());
                            guard.1.extend(extra_camps.clone());
                            guard.2.extend(extra_drops.clone());
                        }
                    }
                    dashboard_campaigns.extend(extra_camps);
                    dashboard_drops.extend(extra_drops);
                }
                Err(err) => {
                    tracing::warn!("DropCampaignDetails batch GraphQL error: {err}");
                    if state.is_debug_mode() {
                        error_logs.push(LogEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            timestamp: Utc::now(),
                            category: LogCategory::Error,
                            channel_login: None,
                            message: i18n::log_drops_gql_error(
                                lang,
                                "DropCampaignDetails",
                                &err.to_string(),
                            ),
                            giveaway_command: None,
                            giveaway_auto_sent: None,
                            is_debug: true,
                        });
                    }
                }
            }
        }
        dashboard_campaigns.extend(cached_camps);
        dashboard_drops.extend(cached_drops);
    }

    let (channel_campaigns, channel_drops, _per_channel_campaigns) = if !live_channel_ids.is_empty() {
        match state
            .gql
            .fetch_channel_drop_campaigns(session, &live_channel_ids)
            .await
        {
            Ok(triple) => triple,
            Err(err) => {
                tracing::warn!("DropsHighlightService_AvailableDrops GraphQL error: {err}");
                error_logs.push(LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Error,
                    channel_login: None,
                    message: i18n::log_drops_gql_error(
                        lang,
                        "DropsHighlightService_AvailableDrops",
                        &err.to_string(),
                    ),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                });
                (Vec::new(), Vec::new(), HashMap::new())
            }
        }
    } else {
        (Vec::new(), Vec::new(), HashMap::new())
    };

    for entry in error_logs {
        if state.push_log(entry.clone()).await {
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
        }
    }

    let inventory_count = inventory_drops.len();

    // Merge and deduplicate active campaigns for the scheduler & per-channel eligibility
    let mut merged_campaigns: HashMap<String, ActiveDropCampaign> = HashMap::new();
    for camp in channel_campaigns.into_iter().chain(dashboard_campaigns) {
        if camp.id.is_empty() {
            continue;
        }
        merged_campaigns
            .entry(camp.id.clone())
            .and_modify(|existing| {
                if existing.name.is_empty() && !camp.name.is_empty() {
                    existing.name = camp.name.clone();
                }
                if existing.description.is_none() {
                    existing.description = camp.description.clone();
                }
                if existing.game_id.is_none() {
                    existing.game_id = camp.game_id.clone();
                }
                if existing.game_name.is_none() {
                    existing.game_name = camp.game_name.clone();
                }
                if existing.image_url.is_none() {
                    existing.image_url = camp.image_url.clone();
                }
                if existing.start_at.is_none() {
                    existing.start_at = camp.start_at;
                }
                if existing.end_at.is_none() {
                    existing.end_at = camp.end_at;
                }
                if existing.account_link_url.is_none() {
                    existing.account_link_url = camp.account_link_url.clone();
                }
                if existing.details_url.is_none() {
                    existing.details_url = camp.details_url.clone();
                }
                if existing.required_subs.is_none() {
                    existing.required_subs = camp.required_subs;
                }
                if !camp.is_farmable {
                    existing.is_farmable = false;
                    existing.campaign_type = camp.campaign_type;
                }
                existing.is_account_connected =
                    existing.is_account_connected || camp.is_account_connected;
                existing.requires_account_link = (existing.requires_account_link
                    || camp.requires_account_link)
                    && !existing.is_account_connected;
                existing.allow_is_enabled = existing.allow_is_enabled || camp.allow_is_enabled;
                for ch_id in &camp.allowed_channel_ids {
                    if !existing.allowed_channel_ids.contains(ch_id) {
                        existing.allowed_channel_ids.push(ch_id.clone());
                    }
                }
                for ch_login in &camp.allowed_channel_logins {
                    if !existing
                        .allowed_channel_logins
                        .iter()
                        .any(|l| l.eq_ignore_ascii_case(ch_login))
                    {
                        existing.allowed_channel_logins.push(ch_login.clone());
                    }
                }
            })
            .or_insert(camp);
    }
    let mut merged_campaign_vec: Vec<ActiveDropCampaign> = merged_campaigns.into_values().collect();
    let dashboard_campaigns_count = merged_campaign_vec.len();

    let mut merged_drops = merge_drop_progress_items(
        inventory_drops,
        channel_drops,
        dashboard_drops,
        &monitored_channel_ids,
        &monitored_game_ids,
    );

    // Cross-match all merged drops & active campaigns against Twitch's global `gameEventDrops`
    // history so items already claimed outside TwitchViewer (browser/mobile) are marked claimed
    // (current_minutes = required_minutes) and 100%-claimed campaigns are marked `is_completed = true`.
    crate::twitch::gql::apply_claimed_benefits_to_drops(
        &mut merged_drops,
        &mut merged_campaign_vec,
        &claimed_benefits,
    );

    *state.active_campaigns.write().await = merged_campaign_vec;

    // Warn once per session in Logs ONLY for unlinked campaigns relevant to the user's monitored
    // channels/games or currently targeted by Auto-Farm (never spamming all ~50 global campaigns).
    {
        let af_camp_id = state.auto_farm.read().await.campaign_id.clone();
        let mut warned = state.warned_unlinked_campaigns.write().await;
        let mut unlinked_logs: Vec<LogEntry> = Vec::new();
        for d in &merged_drops {
            let is_relevant = af_camp_id.as_deref() == Some(d.campaign_id.as_str())
                || d.game_id
                    .as_ref()
                    .map(|g| monitored_game_ids.contains(g))
                    .unwrap_or(false)
                || d.allowed_channel_ids
                    .iter()
                    .any(|id| monitored_channel_ids.contains(id));
            if is_relevant
                && d.requires_account_link
                && !d.campaign_id.is_empty()
                && warned.insert(d.campaign_id.clone())
            {
                let link_url = d
                    .account_link_url
                    .as_deref()
                    .unwrap_or("https://www.twitch.tv/drops/campaigns");
                let camp_name = if d.campaign_name.trim().is_empty() {
                    d.benefit_name.as_str()
                } else {
                    d.campaign_name.as_str()
                };
                unlinked_logs.push(LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Drops,
                    channel_login: None,
                    message: i18n::log_drops_account_not_connected(lang, camp_name, link_url),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                });
            }
        }
        drop(warned);
        for entry in unlinked_logs {
            state.push_log(entry.clone()).await;
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
        }
    }

    let count = merged_drops.len();
    *state.drops.write().await = merged_drops;

    let claimed_any = claim_ready_drops_if_enabled(app, session).await;

    // Auto-stop Campaign Auto-Farm immediately when 100% of its rewards are claimed
    if is_auto_farm_campaign_completed(&state).await {
        let _ = stop_campaign_auto_farm_internal(app, true).await;
    }

    if claimed_any {
        // After claiming a tier (e.g., tier 1 of a multi-tier Twitch badge), re-fetch shortly
        // so unlocked next-tier drops appear immediately in the Drops tab.
        let app_clone = app.clone();
        let sess_clone = session.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let st = app_clone.state();
            if let Ok(inv) = st.gql.fetch_drops_inventory(&sess_clone).await {
                let existing = st.drops.read().await.clone();
                let mut camps = st.active_campaigns.read().await.clone();
                let (ch_ids, game_ids) = {
                    let cfg = st.config.read().await;
                    let rt = st.channels_runtime.read().await;
                    let c: HashSet<String> = cfg
                        .channels
                        .iter()
                        .filter(|ch| ch.enabled)
                        .map(|ch| ch.channel_id.clone())
                        .collect();
                    let g: HashSet<String> = rt
                        .values()
                        .filter(|r| r.is_live)
                        .filter_map(|r| r.game_id.clone())
                        .collect();
                    (c, g)
                };
                let mut updated = merge_drop_progress_items(
                    inv.in_progress_drops,
                    Vec::new(),
                    existing,
                    &ch_ids,
                    &game_ids,
                );
                crate::twitch::gql::apply_claimed_benefits_to_drops(
                    &mut updated,
                    &mut camps,
                    &inv.claimed_benefits,
                );
                *st.active_campaigns.write().await = camps;
                *st.drops.write().await = updated;
                emit_if_window_open(&app_clone, EVENT_STATE_CHANGED, ());
            }
        });
    }

    *refresh_guard = Some(Instant::now());
    drop(refresh_guard);

    sync_all_sockets_and_slots(app).await;

    // Emit clean EN/FR Drops diagnostic summary (Inventory count, Dashboard count, watched slots eligibility)
    // whenever the summary changes or on manual refresh (`force == true`).
    {
        let s1 = state.slot_1.read().await.clone();
        let s2 = state.slot_2.read().await.clone();
        let rt_map = state.channels_runtime.read().await;
        let drops_snap = state.drops.read().await.clone();
        let mut slot_parts: Vec<String> = Vec::new();
        for slot_login in [s1, s2].into_iter().flatten() {
            if let Some(rt) = rt_map
                .values()
                .find(|r| r.login.eq_ignore_ascii_case(&slot_login) && r.is_live)
            {
                if rt.has_active_drops {
                    let camp_name = rt
                        .active_drop_campaign_name
                        .as_deref()
                        .unwrap_or("Twitch Drops");
                    let target_drop = drops_snap.iter().find(|d| {
                        !d.is_claimed
                            && rt
                                .active_drop_campaign_id
                                .as_deref()
                                .map(|cid| d.campaign_id == cid)
                                .unwrap_or(false)
                    });
                    let (drop_id, cur_m, req_m) = match target_drop {
                        Some(d) => (
                            if d.drop_id.is_empty() {
                                "-"
                            } else {
                                d.drop_id.as_str()
                            },
                            d.current_minutes,
                            d.required_minutes,
                        ),
                        None => ("-", 0, 0),
                    };
                    slot_parts.push(i18n::log_drops_slot_eligible_item(
                        lang, &rt.login, camp_name, drop_id, cur_m, req_m,
                    ));
                } else {
                    slot_parts.push(i18n::log_drops_slot_ineligible_item(
                        lang,
                        &rt.login,
                        rt.game_name.as_deref(),
                    ));
                }
            }
        }
        drop(rt_map);

        let watched_summary = if slot_parts.is_empty() {
            i18n::log_drops_slot_none_watched(lang).to_string()
        } else {
            slot_parts.join(" | ")
        };
        let diag_msg = i18n::log_drops_sync_diagnostic(
            lang,
            inventory_count,
            dashboard_campaigns_count,
            &watched_summary,
        );
        if state.is_debug_mode() {
            let should_log = {
                let mut last_diag = state.last_drops_sync_diag.write().await;
                let changed = last_diag.as_deref() != Some(diag_msg.as_str());
                if force || changed {
                    *last_diag = Some(diag_msg.clone());
                    true
                } else {
                    false
                }
            };
            if should_log {
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Drops,
                    channel_login: None,
                    message: diag_msg,
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: true,
                };
                if state.push_log(entry.clone()).await {
                    emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                }
            }
        }
    }

    if force {
        let app_clone = app.clone();
        tokio::spawn(async move {
            let _ = run_drop_current_session_check(&app_clone, true).await;
        });
    }

    // Warn once per (channel_id, game_id) if an actively watched slot has no active Drop campaign
    {
        let s1 = state.slot_1.read().await.clone();
        let s2 = state.slot_2.read().await.clone();
        let rt_map = state.channels_runtime.read().await;
        let mut warned = state.warned_no_drops_channels.write().await;
        let mut no_drop_logs: Vec<LogEntry> = Vec::new();

        for slot_login in [s1, s2].into_iter().flatten() {
            if let Some(rt) = rt_map
                .values()
                .find(|r| r.login.eq_ignore_ascii_case(&slot_login) && r.is_live)
            {
                let prefix = format!("{}::", rt.channel_id);
                if rt.has_active_drops {
                    warned.retain(|k| !k.starts_with(&prefix));
                } else {
                    let key = format!(
                        "{}::{}",
                        rt.channel_id,
                        rt.game_id.as_deref().unwrap_or("-")
                    );
                    if warned.insert(key) {
                        no_drop_logs.push(LogEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            timestamp: Utc::now(),
                            category: LogCategory::Drops,
                            channel_login: Some(rt.login.clone()),
                            message: i18n::log_drops_no_campaign_on_channel(
                                lang,
                                &rt.login,
                                rt.game_name.as_deref(),
                            ),
                            giveaway_command: None,
                            giveaway_auto_sent: None,
                            is_debug: false,
                        });
                    }
                }
            }
        }
        drop(warned);
        drop(rt_map);

        for entry in no_drop_logs {
            if state.push_log(entry.clone()).await {
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
        }
    }

    count
}

pub async fn run_active_bonus_chest_fallback(app: &RuntimeContext) {
    let state = app.state();
    if state.paused.load(Ordering::Relaxed) {
        return;
    }
    let Some(session) = state.session.read().await.clone() else {
        return;
    };

    let active_logins: Vec<String> = state
        .channels_runtime
        .read()
        .await
        .values()
        .filter(|rt| rt.is_watching && rt.is_live)
        .map(|rt| rt.login.clone())
        .collect();

    if active_logins.is_empty() {
        return;
    }

    let lang = state.lang();
    match state
        .gql
        .fetch_active_channel_points_context(&session, &active_logins)
        .await
    {
        Ok(items) => {
            let now = Utc::now();
            let mut claims: Vec<(String, String)> = Vec::new();
            let mut delta_logs: Vec<LogEntry> = Vec::new();
            let mut total_delta: u64 = 0;

            {
                let mut rt_map = state.channels_runtime.write().await;
                let mut cache = state.cache.write().await;
                for item in items {
                    let ch_id = item.channel_id;
                    let login = item.login;
                    let balance = item.balance;
                    let claim_id = item.available_claim_id;
                    if let Some(rt) = rt_map.get_mut(&ch_id) {
                        rt.is_subscribed = item.is_subscribed;
                        rt.sub_tier = item.sub_tier;
                        if let Some(bal) = balance {
                            if let Some(prev) = rt.points_balance {
                                if bal > prev {
                                    let delta = bal - prev;
                                    rt.points_session_gain += delta;
                                    total_delta += delta;
                                    delta_logs.push(LogEntry {
                                        id: uuid::Uuid::new_v4().to_string(),
                                        timestamp: now,
                                        category: LogCategory::Points,
                                        channel_login: Some(login.clone()),
                                        message: i18n::log_points_gql_delta(lang, &login, delta, bal),
                                        giveaway_command: None,
                                        giveaway_auto_sent: None,
                                        is_debug: false,
                                    });
                                }
                            }
                            rt.points_balance = Some(bal);
                            rt.points_updated_at = Some(now);
                        }
                        rt.available_claim_id = claim_id.clone();
                    }
                    let c = cache.channels.entry(ch_id.clone()).or_default();
                    c.is_subscribed = item.is_subscribed;
                    c.sub_tier = item.sub_tier;
                    if let Some(bal) = balance {
                        c.points_balance = Some(bal);
                        c.points_updated_at = Some(now);
                    }
                    if let Some(cid) = claim_id {
                        claims.push((ch_id, cid));
                    }
                }
                let _ = state.storage.save_state_cache(&cache);
            }

            if total_delta > 0 {
                state.record_stat(|s| s.points_earned += total_delta).await;
            }
            for entry in delta_logs {
                state.push_log(entry.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }

            for (ch_id, claim_id) in claims {
                claim_bonus_chest_if_enabled(app, &session, &ch_id, &claim_id).await;
            }
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        Err(err) => {
            tracing::warn!("Active bonus chest GQL fallback failed: {err}");
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: None,
                message: i18n::log_bonus_poll_error(lang, &err.to_string()),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            state.push_log(entry.clone()).await;
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
        }
    }
}

/// Strict per-slot Spade heartbeat cadence: 60 seconds (never below 59s so Twitch never drops
/// a `minute-watched` event as a duplicate), with a 15-second stagger between Slot 1 and Slot 2.
const SPADE_HEARTBEAT_INTERVAL: Duration = Duration::from_secs(60);
const SPADE_MIN_CADENCE_GUARD: Duration = Duration::from_secs(59);
const SPADE_SLOT_STAGGER: Duration = Duration::from_secs(15);

/// Selects the SINGLE live watching slot allowed to hold an active Usher HLS video stream
/// (`(channel_id, login, broadcast_id, has_active_drops, campaign_name)`).
///
/// Twitch strictly enforces only 1 active Drops video stream at a time: running Usher HLS
/// chunk `HEAD` loops on 2 slots simultaneously stalls Drops progress.
/// Priority:
/// 1. `selected_drops_channel` (when live & watching)
/// 2. Any live watching slot with `has_active_drops == true` (Slot 1 preferred over Slot 2)
/// 3. Slot 1 (fallback when no Drops campaign is currently detected, still strictly 1 stream)
async fn select_single_hls_target(
    state: &AppState,
) -> Option<(String, String, String, bool, Option<String>)> {
    let s1 = state.slot_1.read().await.clone();
    let s2 = state.slot_2.read().await.clone();
    let selected_drops = state.selected_drops_channel.read().await.clone();
    let rt_map = state.channels_runtime.read().await;

    let find_live_slot = |login: &str| {
        rt_map.values().find(|r| {
            r.login.eq_ignore_ascii_case(login)
                && r.is_watching
                && r.is_live
                && r.broadcast_id.is_some()
        })
    };

    let rt_s1 = s1.as_deref().and_then(find_live_slot);
    let rt_s2 = s2.as_deref().and_then(find_live_slot);

    let chosen = if let Some(ref sel) = selected_drops {
        rt_s1
            .filter(|r| r.login.eq_ignore_ascii_case(sel))
            .or_else(|| rt_s2.filter(|r| r.login.eq_ignore_ascii_case(sel)))
    } else {
        None
    }
    .or_else(|| rt_s1.filter(|r| r.has_active_drops))
    .or_else(|| rt_s2.filter(|r| r.has_active_drops))
    .or(rt_s1)
    .or(rt_s2)?;

    Some((
        chosen.channel_id.clone(),
        chosen.login.clone(),
        chosen.broadcast_id.clone()?,
        chosen.has_active_drops,
        chosen.active_drop_campaign_name.clone(),
    ))
}

/// Ensures an authenticated lightweight Usher HLS session exists for `(channel_id, broadcast_id)`.
/// Opens `PlaybackAccessToken` -> `usher.ttvnw.net` lowest VIDEO `.m3u8` (`160p30`, never `audio_only`) ->
/// sends initial `HEAD` requests across all chunks in the live window, and logs validation + auth token status.
async fn ensure_hls_session_for_slot(
    app: &RuntimeContext,
    session: &StoredSession,
    channel_id: &str,
    login: &str,
    broadcast_id: &str,
) -> Option<HlsSession> {
    let state = app.state();

    // Fast path: reuse existing HLS session for the same live broadcast
    {
        let map = state.hls_sessions.read().await;
        if let Some(existing) = map.get(channel_id) {
            if existing.broadcast_id == broadcast_id {
                return Some(existing.clone());
            }
        }
    }

    let key = format!("{channel_id}::{broadcast_id}");
    // Atomic check-and-insert BEFORE awaiting network I/O to avoid duplicate concurrent opens
    {
        let mut in_flight = state.playback_initialized_broadcasts.write().await;
        if in_flight.contains(&key) {
            drop(in_flight);
            return state.hls_sessions.read().await.get(channel_id).cloned();
        }
        if in_flight.len() > 256 {
            in_flight.clear();
        }
        in_flight.insert(key.clone());
    }

    let lang = state.lang();
    match hls::open_hls_session(
        &state.http,
        &state.gql,
        session,
        channel_id,
        login,
        broadcast_id,
    )
    .await
    {
        Ok(mut hls_sess) => {
            if !hls_sess.user_id_authenticated || hls_sess.forbidden {
                let warn_entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Error,
                    channel_login: Some(login.to_string()),
                    message: i18n::log_hls_unauthenticated_token(
                        lang,
                        login,
                        &hls_sess.client_id_used,
                        hls_sess.forbidden,
                        hls_sess.forbidden_reason.as_deref(),
                    ),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                };
                if state.push_log(warn_entry.clone()).await {
                    emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry: warn_entry });
                }
            }

            // Immediately validate the video edge with zero-bandwidth HEAD requests across all playlist chunks
            match hls::heartbeat_hls_segment(&state.http, &hls_sess).await {
                Ok(report) => {
                    hls_sess.last_segment_head_at = Some(Instant::now());
                    if state.is_debug_mode() {
                        hls_sess.confirmed_logged = true;
                        let entry = LogEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            timestamp: Utc::now(),
                            category: LogCategory::Drops,
                            channel_login: Some(login.to_string()),
                            message: i18n::log_hls_stream_validated(
                                lang,
                                login,
                                &hls_sess.quality,
                                &hls_sess.client_id_used,
                                hls_sess.user_id_authenticated,
                                report.chunks_checked,
                                &hls_sess.play_session_id,
                                report.status_code,
                            ),
                            giveaway_command: None,
                            giveaway_auto_sent: None,
                            is_debug: true,
                        };
                        if state.push_log(entry.clone()).await {
                            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                        }
                    }
                }
                Err(err) => {
                    let entry = LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::Error,
                        channel_login: Some(login.to_string()),
                        message: i18n::log_hls_error(lang, login, &err.to_string()),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: false,
                    };
                    if state.push_log(entry.clone()).await {
                        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                    }
                }
            }
            // Enforce strictly 1 active Usher HLS session globally
            let mut sessions = state.hls_sessions.write().await;
            sessions.retain(|cid, _| cid == channel_id);
            sessions.insert(channel_id.to_string(), hls_sess.clone());
            Some(hls_sess)
        }
        Err(err) => {
            state.playback_initialized_broadcasts.write().await.remove(&key);
            let err_str = err.to_string();
            tracing::warn!("Usher HLS open failed for {login}: {err_str}");
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: Some(login.to_string()),
                message: i18n::log_hls_error(lang, login, &err_str),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            if state.push_log(entry.clone()).await {
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
            None
        }
    }
}

/// 20-second lightweight HLS maintenance loop (aligned with TwitchDropsMiner Oct 2026 `send_watch`):
/// - Strictly maintains ONLY ONE active Usher HLS video stream (the Drops-focused slot) so the
///   secondary channel points slot NEVER conflicts with Twitch's single-stream Drops tracker.
/// - Sends `GET` (low-bandwidth video `.m3u8` with `Connection: close`) + `HEAD` on every chunk URL.
/// - Automatically renews `PlaybackAccessToken` + Usher playlist on HTTP `401`/`403`/`404`.
pub(crate) async fn run_hls_heartbeat_tick(app: &RuntimeContext) {
    let state = app.state();
    if state.paused.load(Ordering::Relaxed) {
        state.hls_sessions.write().await.clear();
        return;
    }
    let Some(session) = state.session.read().await.clone() else {
        return;
    };

    let Some((channel_id, login, broadcast_id, _has_drops, _camp_name)) =
        select_single_hls_target(&state).await
    else {
        state.hls_sessions.write().await.clear();
        return;
    };

    // Prune any non-focus HLS session immediately so Twitch only sees ONE active video stream
    {
        state
            .hls_sessions
            .write()
            .await
            .retain(|cid, _| cid == &channel_id);
    }

    let lang = state.lang();
    let existing = {
        let map = state.hls_sessions.read().await;
        map.get(&channel_id)
            .filter(|h| h.broadcast_id == broadcast_id)
            .cloned()
    };

    let Some(mut hls_sess) = existing else {
        let _ =
            ensure_hls_session_for_slot(app, &session, &channel_id, &login, &broadcast_id).await;
        return;
    };

    // Respect 18s minimum spacing between playlist chunk HEAD sweeps
    if hls_sess
        .last_segment_head_at
        .map(|t| t.elapsed() < Duration::from_secs(18))
        .unwrap_or(false)
    {
        return;
    }

    match hls::heartbeat_hls_segment(&state.http, &hls_sess).await {
        Ok(report) => {
            let first_confirm = !hls_sess.confirmed_logged && state.is_debug_mode();
            if first_confirm {
                hls_sess.confirmed_logged = true;
            }
            hls_sess.last_segment_head_at = Some(Instant::now());
            state
                .hls_sessions
                .write()
                .await
                .insert(channel_id.clone(), hls_sess.clone());

            if first_confirm {
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Drops,
                    channel_login: Some(login.clone()),
                    message: i18n::log_hls_stream_validated(
                        lang,
                        &login,
                        &hls_sess.quality,
                        &hls_sess.client_id_used,
                        hls_sess.user_id_authenticated,
                        report.chunks_checked,
                        &hls_sess.play_session_id,
                        report.status_code,
                    ),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: true,
                };
                if state.push_log(entry.clone()).await {
                    emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                }
            }
        }
        Err(HlsHeartbeatError::SessionExpired(code)) => {
            tracing::info!(
                "Usher HLS session expired for {login} (HTTP {code}); renewing PlaybackAccessToken + playlist."
            );
            let key = format!("{channel_id}::{broadcast_id}");
            state.hls_sessions.write().await.remove(&channel_id);
            state
                .playback_initialized_broadcasts
                .write()
                .await
                .remove(&key);
            let renewed =
                ensure_hls_session_for_slot(app, &session, &channel_id, &login, &broadcast_id)
                    .await;
            if renewed.is_none() {
                let is_af_channel = state
                    .auto_farm
                    .read()
                    .await
                    .channel_id
                    .as_deref()
                    == Some(channel_id.as_str());
                if is_af_channel {
                    let app_clone = app.clone();
                    let old_login = login.clone();
                    tokio::spawn(async move {
                        rotate_auto_farm_channel(&app_clone, Some(old_login)).await;
                    });
                }
            }
        }
        Err(err) => {
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: Some(login.clone()),
                message: i18n::log_hls_error(lang, &login, &err.to_string()),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            if state.push_log(entry.clone()).await {
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
        }
    }
}

/// Polls Twitch's `DropCurrentSessionContext` for the single active Drops-focused slot:
/// - Updates `state.drops` live even if Hermes WebSocket misses a `drop-progress` push.
/// - Emits clean EN/FR diagnostic logs showing whether Twitch's backend confirms an active Drop
///   session or returns `null` (with an explicit TV/Console token hint when applicable).
pub(crate) async fn run_drop_current_session_check(app: &RuntimeContext, force_log: bool) -> bool {
    let state = app.state();
    if state.paused.load(Ordering::Relaxed) {
        return false;
    }
    let Some(session) = state.session.read().await.clone() else {
        return false;
    };

    let Some((channel_id, login, _broadcast_id, has_active_drops, campaign_name)) =
        select_single_hls_target(&state).await
    else {
        return false;
    };

    // Only poll DropCurrentSessionContext when the focused slot actually has an active Drop campaign
    if !has_active_drops {
        return false;
    }

    let lang = state.lang();
    match state
        .gql
        .fetch_drop_current_session(&session, &channel_id)
        .await
    {
        Ok(Some(curr)) => {
            let mut need_claim_refresh = false;
            let mut state_changed = false;
            {
                let mut drops = state.drops.write().await;
                if let Some(d) = drops.iter_mut().find(|d| d.drop_id == curr.drop_id) {
                    if curr.current_minutes_watched > d.current_minutes {
                        d.current_minutes = curr.current_minutes_watched;
                        state_changed = true;
                    }
                    if curr.required_minutes_watched > d.required_minutes {
                        d.required_minutes = curr.required_minutes_watched;
                        state_changed = true;
                    }
                    if !d.is_claimed
                        && d.required_minutes > 0
                        && d.current_minutes >= d.required_minutes
                    {
                        need_claim_refresh = true;
                    }
                } else {
                    need_claim_refresh = true;
                }
            }

            if state.is_debug_mode() {
                let diag_key = format!(
                    "active::{}::{}/{}",
                    curr.drop_id, curr.current_minutes_watched, curr.required_minutes_watched
                );
                let should_log = {
                    let mut map = state.last_drops_session_diag.write().await;
                    let changed = map.get(&channel_id).map(String::as_str) != Some(diag_key.as_str());
                    if force_log || changed {
                        map.insert(channel_id.clone(), diag_key);
                        true
                    } else {
                        false
                    }
                };
                if should_log {
                    let entry = LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::Drops,
                        channel_login: Some(login.clone()),
                        message: i18n::log_drops_current_session_active(
                            lang,
                            &login,
                            &curr.drop_id,
                            curr.current_minutes_watched,
                            curr.required_minutes_watched,
                            curr.game_name.as_deref(),
                        ),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: true,
                    };
                    if state.push_log(entry.clone()).await {
                        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                    }
                }
            }

            if state_changed {
                emit_if_window_open(app, EVENT_STATE_CHANGED, ());
            }
            need_claim_refresh
        }
        Ok(None) => {
            if state.is_debug_mode() {
                let camp_label = campaign_name.as_deref().unwrap_or("Twitch Drops");
                let is_tv = session.client_id == CLIENT_ID_DEVICE_TV;
                let diag_key = format!("null::{camp_label}::{is_tv}");
                let should_log = {
                    let mut map = state.last_drops_session_diag.write().await;
                    let changed = map.get(&channel_id).map(String::as_str) != Some(diag_key.as_str());
                    if force_log || changed {
                        map.insert(channel_id.clone(), diag_key);
                        true
                    } else {
                        false
                    }
                };
                if should_log {
                    let entry = LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::Drops,
                        channel_login: Some(login.clone()),
                        message: i18n::log_drops_current_session_null(
                            lang, &login, camp_label, is_tv,
                        ),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: true,
                    };
                    if state.push_log(entry.clone()).await {
                        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                    }
                }
            }
            false
        }
        Err(err) => {
            tracing::warn!("DropCurrentSessionContext error on {login}: {err}");
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: Some(login),
                message: i18n::log_drops_gql_error(
                    lang,
                    "DropCurrentSessionContext",
                    &err.to_string(),
                ),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            if state.push_log(entry.clone()).await {
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
            false
        }
    }
}

async fn run_spade_heartbeat_tick(app: &RuntimeContext) {
    let state = app.state();
    if state.paused.load(Ordering::Relaxed) {
        return;
    }
    let Some(session) = state.session.read().await.clone() else {
        return;
    };

    // Fast path: check which active watching slots are actually DUE (>= 60s since last heartbeat)
    let due_logins: Vec<String> = {
        let rt_map = state.channels_runtime.read().await;
        let last_map = state.spade_last_sent_at.read().await;
        rt_map
            .values()
            .filter(|rt| {
                rt.is_watching
                    && rt.is_live
                    && rt.broadcast_id.is_some()
                    && last_map
                        .get(&rt.channel_id)
                        .map(|ts| ts.elapsed() >= SPADE_HEARTBEAT_INTERVAL)
                        .unwrap_or(true)
            })
            .map(|rt| rt.login.clone())
            .collect()
    };

    if due_logins.is_empty() {
        return;
    }

    // Refresh fresh `broadcast_id`, live status, and `game_id`/`game_name` for due active
    // Spade slots right before sending, so restarted streams or category changes are caught immediately.
    let mut game_changed_on_active_slot = false;
    if let Ok(fresh_streams) = state
        .gql
        .fetch_active_stream_metadata(&session, &due_logins)
        .await
    {
        let mut slot_changed = false;
        {
            let mut rt_map = state.channels_runtime.write().await;
            for snap in fresh_streams {
                if let Some(entry) = rt_map.get_mut(&snap.channel_id) {
                    if !snap.is_live || snap.broadcast_id.is_none() {
                        entry.is_live = false;
                        entry.is_watching = false;
                        entry.broadcast_id = None;
                        entry.has_active_drops = false;
                        entry.active_drop_campaign_id = None;
                        entry.active_drop_campaign_name = None;
                        entry.active_drop_is_account_connected = false;
                        entry.active_drop_requires_account_link = false;
                        entry.active_drop_account_link_url = None;
                        entry.watch_streak_watched_minutes = 0;
                        entry.watch_streak_loan_active = false;
                        entry.watching_since = None;
                        entry.watching_accumulated_secs = 0;
                        slot_changed = true;
                    } else {
                        if entry.broadcast_id != snap.broadcast_id {
                            tracing::info!(
                                "Refreshed broadcast_id for {}: {:?} -> {:?}",
                                entry.login,
                                entry.broadcast_id,
                                snap.broadcast_id
                            );
                            entry.watch_streak_watched_minutes = 0;
                            entry.watch_streak_loan_active = false;
                            entry.watching_since = Some(Utc::now().timestamp());
                            entry.watching_accumulated_secs = 0;
                        }
                        if entry.game_id != snap.game_id {
                            game_changed_on_active_slot = true;
                        }
                        entry.is_live = true;
                        entry.broadcast_id = snap.broadcast_id;
                        entry.game_id = snap.game_id;
                        entry.game_name = snap.game_name;
                    }
                }
            }
        }
        if slot_changed {
            sync_all_sockets_and_slots(app).await;
        }
    }

    if game_changed_on_active_slot {
        refresh_drops_and_autoclaim(app, &session).await;
    }

    struct SpadeTarget {
        slot_num: u8,
        channel_id: String,
        broadcast_id: String,
        login: String,
        game_id: Option<String>,
        game_name: Option<String>,
        drops_focus: bool,
        hidden: bool,
    }

    let watched_targets: Vec<SpadeTarget> = {
        let s1 = state.slot_1.read().await.clone();
        let s2 = state.slot_2.read().await.clone();
        let selected_drops = state.selected_drops_channel.read().await.clone();
        let rt_map = state.channels_runtime.read().await;
        let last_map = state.spade_last_sent_at.read().await;

        let is_due = |ch_id: &str| -> bool {
            last_map
                .get(ch_id)
                .map(|ts| ts.elapsed() >= SPADE_MIN_CADENCE_GUARD)
                .unwrap_or(true)
        };

        let rt_s1 = s1.as_deref().and_then(|l| {
            rt_map
                .values()
                .find(|r| r.login.eq_ignore_ascii_case(l) && r.is_watching && r.is_live && r.broadcast_id.is_some())
        });
        let rt_s2 = s2.as_deref().and_then(|l| {
            rt_map
                .values()
                .find(|r| r.login.eq_ignore_ascii_case(l) && r.is_watching && r.is_live && r.broadcast_id.is_some())
        });
        let s1_drops = rt_s1.map(|r| r.has_active_drops).unwrap_or(false);
        let s2_drops = rt_s2.map(|r| r.has_active_drops).unwrap_or(false);

        let mut list = Vec::with_capacity(2);
        if let Some(rt) = rt_s1 {
            if is_due(&rt.channel_id) {
                let focus = compute_spade_focus(1, &rt.login, s1_drops, s2_drops, selected_drops.as_deref());
                list.push(SpadeTarget {
                    slot_num: 1,
                    channel_id: rt.channel_id.clone(),
                    broadcast_id: rt.broadcast_id.clone().unwrap_or_default(),
                    login: rt.login.clone(),
                    game_id: rt.game_id.clone(),
                    game_name: rt.game_name.clone(),
                    drops_focus: focus.drops_focus,
                    hidden: focus.hidden,
                });
            }
        }
        if let Some(rt) = rt_s2 {
            if is_due(&rt.channel_id) {
                let focus = compute_spade_focus(2, &rt.login, s2_drops, s1_drops, selected_drops.as_deref());
                list.push(SpadeTarget {
                    slot_num: 2,
                    channel_id: rt.channel_id.clone(),
                    broadcast_id: rt.broadcast_id.clone().unwrap_or_default(),
                    login: rt.login.clone(),
                    game_id: rt.game_id.clone(),
                    game_name: rt.game_name.clone(),
                    drops_focus: focus.drops_focus,
                    hidden: focus.hidden,
                });
            }
        }
        list
    };

    if watched_targets.is_empty() {
        return;
    }

    let hls_focus_channel_id = select_single_hls_target(&state)
        .await
        .map(|(cid, _, _, _, _)| cid);

    let lang = state.lang();
    let mut succeeded_channels: Vec<(String, String)> = Vec::new();
    for target in watched_targets {
        // Stagger Slot 1 and Slot 2 Spade beacons by 15s so the 2 slots never burst simultaneously
        {
            let global_last = state.spade_last_global_sent.read().await;
            if let Some((ref prev_ch, ts)) = *global_last {
                if prev_ch != &target.channel_id && ts.elapsed() < SPADE_SLOT_STAGGER {
                    continue;
                }
            }
        }

        // Only attach/open Usher HLS on the single Drops-focused slot (never 2 HLS video streams simultaneously)
        let hls_opt = if hls_focus_channel_id.as_deref() == Some(target.channel_id.as_str()) {
            ensure_hls_session_for_slot(
                app,
                &session,
                &target.channel_id,
                &target.login,
                &target.broadcast_id,
            )
            .await
        } else {
            None
        };

        // Reserve cadence slot right before sending so concurrent immediate/tick triggers can never double-send < 59s
        {
            let mut last_map = state.spade_last_sent_at.write().await;
            if last_map
                .get(&target.channel_id)
                .map(|ts| ts.elapsed() < SPADE_MIN_CADENCE_GUARD)
                .unwrap_or(false)
            {
                continue;
            }
            let now_inst = Instant::now();
            last_map.insert(target.channel_id.clone(), now_inst);
            *state.spade_last_global_sent.write().await =
                Some((target.channel_id.clone(), now_inst));
        }

        match state
            .spade
            .send_minute_watched(SpadeMinuteWatchedParams {
                channel_id: &target.channel_id,
                broadcast_id: &target.broadcast_id,
                channel_login: &target.login,
                user_id: &session.user_id,
                user_login: &session.login,
                client_id: &session.client_id,
                access_token: Some(&session.access_token),
                game_id: target.game_id.as_deref(),
                game_name: target.game_name.as_deref(),
                client_session_id: hls_opt.as_ref().map(|h| h.client_session_id.as_str()),
                page_session_id: hls_opt.as_ref().map(|h| h.page_session_id.as_str()),
                play_session_id: hls_opt.as_ref().map(|h| h.play_session_id.as_str()),
                quality: hls_opt.as_ref().map(|h| h.quality.as_str()),
                hidden: target.hidden,
            })
            .await
        {
            Ok(send_res) => {
                let confirm_key = format!(
                    "{}::{}::{}::{}::{}",
                    target.slot_num,
                    target.login,
                    target.broadcast_id,
                    target.game_id.as_deref().unwrap_or("-"),
                    target.drops_focus
                );
                let is_new_state = {
                    let mut seen = state.spade_confirmed_broadcasts.write().await;
                    if seen.len() > 256 {
                        seen.clear();
                    }
                    seen.insert(confirm_key)
                };
                if state.is_debug_mode() {
                    let msg = if is_new_state {
                        i18n::log_spade_detailed(
                            lang,
                            target.slot_num,
                            &target.login,
                            &target.broadcast_id,
                            target.game_name.as_deref(),
                            target.game_id.as_deref(),
                            target.drops_focus,
                            send_res.status_code,
                        )
                    } else {
                        i18n::log_spade_ok(lang, &target.login, send_res.status_code)
                    };
                    let entry = LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::System,
                        channel_login: Some(target.login.clone()),
                        message: msg,
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: true,
                    };
                    if state.push_log(entry.clone()).await {
                        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                    }

                    if is_new_state {
                        let debug_entry = LogEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            timestamp: Utc::now(),
                            category: LogCategory::Drops,
                            channel_login: Some(target.login.clone()),
                            message: i18n::log_spade_debug(
                                lang,
                                target.slot_num,
                                &target.login,
                                send_res.content_type,
                                send_res.status_code,
                                &send_res.decoded_json,
                            ),
                            giveaway_command: None,
                            giveaway_auto_sent: None,
                            is_debug: true,
                        };
                        if state.push_log(debug_entry.clone()).await {
                            emit_if_window_open(
                                app,
                                EVENT_LOG_ADDED,
                                LogAddedPayload { entry: debug_entry },
                            );
                        }
                    }
                }

                succeeded_channels.push((target.channel_id, target.login));
            }
            Err(err) => {
                // Allow retry on next cycle if send failed
                state.spade_last_sent_at.write().await.remove(&target.channel_id);
                tracing::warn!("Spade heartbeat failed for {}: {err}", target.login);
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Error,
                    channel_login: Some(target.login.clone()),
                    message: i18n::log_spade_error(lang, &target.login, &err.to_string()),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                };
                state.push_log(entry.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
        }
    }

    if succeeded_channels.is_empty() {
        return;
    }

    let mut need_reslot = false;
    let mut goal_notifications: Vec<(String, u32, WatchGoalAction)> = Vec::new();
    let mut streak_completed_logs: Vec<String> = Vec::new();

    {
        let cfg = state.config.read().await;
        let mut runtime = state.channels_runtime.write().await;
        let mut cache = state.cache.write().await;

        for (ch_id, login) in &succeeded_channels {
            if let Some(rt) = runtime.get_mut(ch_id) {
                rt.session_watched_minutes += 1;

                // Track Watch Streak minutes for the current live broadcast session
                if let Some(ref bid) = rt.broadcast_id.clone() {
                    let already_done = rt.watch_streak_completed_broadcast_id.as_deref()
                        == Some(bid.as_str());
                    if !already_done {
                        rt.watch_streak_watched_minutes += 1;
                        if rt.watch_streak_watched_minutes >= WATCH_STREAK_LOAN_MINUTES {
                            rt.watch_streak_completed_broadcast_id = Some(bid.clone());
                            if rt.watch_streak_loan_active {
                                rt.watch_streak_loan_active = false;
                                need_reslot = true;
                                streak_completed_logs.push(login.clone());
                            }
                        }
                    }
                }

                let ch_cfg = cfg.channels.iter().find(|c| &c.channel_id == ch_id);
                if let Some(goal) = ch_cfg.and_then(|c| c.watch_goal.as_ref()) {
                    if !rt.watch_goal_completed {
                        rt.watch_goal_accumulated_minutes += 1;
                        let c_entry = cache.channels.entry(ch_id.clone()).or_default();
                        c_entry.watch_goal_accumulated_minutes = rt.watch_goal_accumulated_minutes;

                        if rt.watch_goal_accumulated_minutes >= goal.target_minutes {
                            rt.watch_goal_completed = true;
                            c_entry.watch_goal_completed = true;
                            goal_notifications.push((
                                login.clone(),
                                goal.target_minutes,
                                goal.action_on_complete,
                            ));
                            if goal.action_on_complete == WatchGoalAction::NotifyAndSwitch {
                                need_reslot = true;
                            }
                        }
                    }
                }
            }
        }

        let _ = state.storage.save_state_cache(&cache);
    }

    let minutes_delta = succeeded_channels.len() as u64;
    state
        .record_stat(|s| s.minutes_watched += minutes_delta)
        .await;

    let lang = state.lang();
    for login in streak_completed_logs {
        let entry = LogEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            category: LogCategory::Points,
            channel_login: Some(login.clone()),
            message: i18n::log_watch_streak_completed(lang, WATCH_STREAK_LOAN_MINUTES, &login),
            giveaway_command: None,
            giveaway_auto_sent: None,
            is_debug: false,
        };
        state.push_log(entry.clone()).await;
        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });

        let bal = state
            .channels_runtime
            .read()
            .await
            .values()
            .find(|c| c.login.eq_ignore_ascii_case(&login))
            .and_then(|c| c.points_balance);
        let mut d_ev = DiscordDispatchEvent::new(
            WebhookEventType::WatchStreak,
            DiscordEventSource::MainChannel,
        );
        d_ev.channel_login = Some(login);
        d_ev.amount_label = Some("+300–450 pts".to_string());
        d_ev.balance = bal;
        state.dispatch_discord(d_ev);
    }

    for (login, target_min, action) in goal_notifications {
        let msg = i18n::log_watch_goal_reached(lang, target_min, &login, action);
        let entry = LogEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            category: LogCategory::System,
            channel_login: Some(login.clone()),
            message: msg.clone(),
            giveaway_command: None,
            giveaway_auto_sent: None,
            is_debug: false,
        };
        state.push_log(entry.clone()).await;
        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });

        if state.config.read().await.giveaways.windows_notifications {
            let url = format!("https://twitch.tv/{login}");
            let _ = send_clickable_url_toast(
                &i18n::toast_goal_reached_title(lang, &login),
                &msg,
                Some(&url),
                Some(i18n::toast_open_channel(lang)),
            );
        }
    }

    if need_reslot {
        sync_all_sockets_and_slots(app).await;
    } else {
        emit_if_window_open(app, EVENT_STATE_CHANGED, ());
    }
}

/// Recomputes active watching slots, updates Tray tooltip/menu, and synchronizes
/// Hermes topics + single multiplexed IRC channel memberships.
pub async fn sync_all_sockets_and_slots(app: &RuntimeContext) {
    let state = app.state();
    let paused = state.paused.load(Ordering::Relaxed);
    let has_session = state.session.read().await.is_some();

    // Auto-release any manual slot whose assigned stream has gone offline or been paused
    {
        let rt_map = state.channels_runtime.read().await;
        let mut cfg = state.config.write().await;
        if cfg.watching.slot_selection_mode == SlotSelectionMode::Manual {
            let channels_ref = &cfg.channels;
            let is_still_live_active = |login: &str| -> bool {
                channels_ref.iter().any(|c| {
                    c.login.eq_ignore_ascii_case(login)
                        && c.is_enabled()
                        && rt_map
                            .get(&c.channel_id)
                            .map(|r| r.is_live && r.broadcast_id.is_some())
                            .unwrap_or(false)
                })
            };
            let release_s1 = cfg
                .watching
                .manual_slot_1
                .as_deref()
                .map(|s1| !is_still_live_active(s1))
                .unwrap_or(false);
            let release_s2 = cfg
                .watching
                .manual_slot_2
                .as_deref()
                .map(|s2| !is_still_live_active(s2))
                .unwrap_or(false);
            if release_s1 {
                cfg.watching.manual_slot_1 = None;
            }
            if release_s2 {
                cfg.watching.manual_slot_2 = None;
            }
            if release_s1 || release_s2 {
                let _ = state.storage.save_config(&cfg);
            }
        }
    }

    let (channels, watching_cfg, giveaways_enabled) = {
        let cfg = state.config.read().await;
        (
            cfg.channels.clone(),
            cfg.watching.clone(),
            cfg.giveaways.enabled,
        )
    };

    // Recompute verified Drops eligibility for every channel before selecting slots and resolving conflicts
    {
        let drops_snap = state.drops.read().await.clone();
        let campaigns_snap = state.active_campaigns.read().await.clone();
        let mut rt_map = state.channels_runtime.write().await;
        for rt in rt_map.values_mut() {
            let elig = evaluate_channel_drop_eligibility(rt, &drops_snap, &campaigns_snap);
            rt.has_active_drops = elig.has_active_drops;
            rt.active_drop_campaign_id = elig.campaign_id;
            rt.active_drop_campaign_name = elig.campaign_name;
            rt.active_drop_is_account_connected = elig.is_account_connected;
            rt.active_drop_requires_account_link = elig.requires_account_link;
            rt.active_drop_account_link_url = elig.account_link_url;
        }
    }

    let allocation: WatchingSlotAllocation = if paused || !has_session {
        WatchingSlotAllocation::default()
    } else {
        let rt = state.channels_runtime.read().await;
        let drops = state.drops.read().await;
        let campaigns = state.active_campaigns.read().await;
        select_watching_slots(&channels, &rt, &drops, &campaigns, &watching_cfg)
    };

    // If Campaign Auto-Farm is active with a live target channel, pin it as the #1 Drops slot
    // (preserving the user's #1 normal live channel on Slot 2 when 2 slots are enabled).
    let af_snap = state.auto_farm.read().await.clone();
    let af_live_target: Option<(String, String)> = if !paused && has_session && !af_snap.waiting_for_live {
        if let (Some(af_cid), Some(af_login)) = (&af_snap.channel_id, &af_snap.channel_login) {
            let rt_map = state.channels_runtime.read().await;
            let is_live = rt_map
                .get(af_cid)
                .map(|r| r.is_live && r.broadcast_id.is_some())
                .unwrap_or(false);
            if is_live {
                Some((af_cid.clone(), af_login.clone()))
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    };

    let mut selected_slots = allocation.active_slots;
    let mut new_slot_1 = allocation.slot_1;
    let mut new_slot_2 = allocation.slot_2;
    let loan_ch_id = allocation.watch_streak_loan_channel_id;

    if let Some((ref af_cid, ref af_login)) = af_live_target {
        let max_slots = watching_cfg.max_active_watching_slots.clamp(1, 2);
        let mut new_selected: HashSet<String> = HashSet::new();
        new_selected.insert(af_cid.clone());

        let secondary_login: Option<String> = if max_slots >= 2 {
            let candidate_login = if new_slot_1
                .as_deref()
                .map(|l| !l.eq_ignore_ascii_case(af_login))
                .unwrap_or(false)
            {
                new_slot_1.clone()
            } else if new_slot_2
                .as_deref()
                .map(|l| !l.eq_ignore_ascii_case(af_login))
                .unwrap_or(false)
            {
                new_slot_2.clone()
            } else {
                None
            };
            if let Some(ref sec_login) = candidate_login {
                let rt_map = state.channels_runtime.read().await;
                if let Some(sec_rt) = rt_map
                    .values()
                    .find(|r| r.login.eq_ignore_ascii_case(sec_login))
                {
                    new_selected.insert(sec_rt.channel_id.clone());
                }
            }
            candidate_login
        } else {
            None
        };

        selected_slots = new_selected;
        new_slot_1 = Some(af_login.clone());
        new_slot_2 = secondary_login;
    }

    // Resolve dual-slot Drops conflict & foreground Drops focus
    let (newly_detected_drops_conflict, conflict_s1_s2) = {
        let rt_map = state.channels_runtime.read().await;
        let s1_has_drops = new_slot_1
            .as_deref()
            .and_then(|l| rt_map.values().find(|r| r.login.eq_ignore_ascii_case(l)))
            .map(|r| r.has_active_drops)
            .unwrap_or(false);
        let s2_has_drops = new_slot_2
            .as_deref()
            .and_then(|l| rt_map.values().find(|r| r.login.eq_ignore_ascii_case(l)))
            .map(|r| r.has_active_drops)
            .unwrap_or(false);

        let mut conflict_guard = state.drops_conflict.write().await;
        let mut selected_guard = state.selected_drops_channel.write().await;
        let prev_conflict = *conflict_guard;

        if let Some((_, ref af_login)) = af_live_target {
            // Campaign Auto-Farm always owns foreground Drops focus with zero conflict banner
            *conflict_guard = false;
            *selected_guard = Some(af_login.to_lowercase());
            (false, (new_slot_1.clone(), new_slot_2.clone()))
        } else {
            let resolution = if paused || !has_session {
                crate::engine::scheduler::DropsConflictResolution::default()
            } else {
                resolve_drops_conflict(
                    new_slot_1.as_deref(),
                    s1_has_drops,
                    new_slot_2.as_deref(),
                    s2_has_drops,
                    selected_guard.as_deref(),
                    watching_cfg.drops_conflict_policy,
                )
            };

            *conflict_guard = resolution.drops_conflict;
            *selected_guard = resolution.selected_drops_channel;

            (
                resolution.drops_conflict && !prev_conflict,
                (new_slot_1.clone(), new_slot_2.clone()),
            )
        }
    };

    let (prev_slot_1, prev_slot_2) = {
        let mut s1 = state.slot_1.write().await;
        let mut s2 = state.slot_2.write().await;
        let prev1 = s1.clone();
        let prev2 = s2.clone();
        *s1 = new_slot_1.clone();
        *s2 = new_slot_2.clone();
        (prev1, prev2)
    };

    let watching_count = selected_slots.len();
    let mut irc_desired: Vec<String> = if paused || !has_session {
        Vec::new()
    } else {
        let rt = state.channels_runtime.read().await;
        select_irc_presence_channels(
            &channels,
            &rt,
            new_slot_1.as_deref(),
            new_slot_2.as_deref(),
            watching_cfg.irc_chat_presence_enabled,
            giveaways_enabled,
        )
    };
    if let Some((_, ref af_login)) = af_live_target {
        let lower = af_login.to_lowercase();
        if !irc_desired.iter().any(|l| l.eq_ignore_ascii_case(&lower)) {
            irc_desired.insert(0, lower);
        }
    }
    let irc_desired_set: HashSet<String> = irc_desired.iter().cloned().collect();
    let mut hermes_enabled: HashSet<String> = HashSet::new();
    let mut hermes_live: HashSet<String> = HashSet::new();
    let mut newly_loaned_login: Option<String> = None;
    let mut slot_transition_logs: Vec<LogEntry> = Vec::new();
    let lang = state.lang();
    let now = Utc::now();
    let now_ts = now.timestamp();

    let mut login_to_broadcast: HashMap<String, String> = HashMap::new();
    let mut newly_assigned_spade_logins: Vec<String> = Vec::new();

    {
        let mut rt_map = state.channels_runtime.write().await;
        for ch in &channels {
            let active = ch.is_enabled();
            if active {
                hermes_enabled.insert(ch.channel_id.clone());
            }
            if let Some(rt) = rt_map.get_mut(&ch.channel_id) {
                if !paused && has_session && active && rt.is_live {
                    hermes_live.insert(ch.channel_id.clone());
                }
                if let Some(ref bid) = rt.broadcast_id {
                    login_to_broadcast.insert(rt.login.to_lowercase(), bid.clone());
                }
                let was_watching = rt.is_watching;
                let now_watching = selected_slots.contains(&ch.channel_id);
                rt.is_watching = now_watching;

                if now_watching && !was_watching {
                    rt.watching_since = Some(now_ts);
                    newly_assigned_spade_logins.push(rt.login.clone());
                    slot_transition_logs.push(LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: now,
                        category: LogCategory::System,
                        channel_login: Some(rt.login.clone()),
                        message: i18n::log_slot_started(lang, &rt.login),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: false,
                    });
                } else if !now_watching && was_watching {
                    if let Some(since) = rt.watching_since.take() {
                        rt.watching_accumulated_secs += (now_ts - since).max(0) as u64;
                    }
                    slot_transition_logs.push(LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: now,
                        category: LogCategory::System,
                        channel_login: Some(rt.login.clone()),
                        message: i18n::log_slot_stopped(lang, &rt.login),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: false,
                    });
                }

                let is_loan = loan_ch_id.as_deref() == Some(ch.channel_id.as_str());
                if is_loan && !rt.watch_streak_loan_active {
                    newly_loaned_login = Some(rt.login.clone());
                }
                rt.watch_streak_loan_active = is_loan;

                let lower_login = ch.login.to_lowercase();
                if paused || !has_session || !irc_desired_set.contains(&lower_login) {
                    if rt.irc_joined {
                        if let Some(since) = rt.irc_since.take() {
                            rt.irc_accumulated_secs += (now_ts - since).max(0) as u64;
                        }
                    }
                    rt.irc_joined = false;
                    rt.irc_connecting = false;
                } else if !rt.irc_joined {
                    rt.irc_connecting = true;
                }
            }
        }

        // Also update runtime flags & Hermes/IRC subscriptions for a temporary Auto-Farm channel
        if let Some((ref af_cid, ref af_login)) = af_live_target {
            if !channels.iter().any(|c| c.channel_id == *af_cid) {
                hermes_enabled.insert(af_cid.clone());
                if !paused && has_session {
                    hermes_live.insert(af_cid.clone());
                }
                if let Some(rt) = rt_map.get_mut(af_cid) {
                    if let Some(ref bid) = rt.broadcast_id {
                        login_to_broadcast.insert(rt.login.to_lowercase(), bid.clone());
                    }
                    rt.has_active_drops = true;
                    if rt.active_drop_campaign_id.is_none() {
                        rt.active_drop_campaign_id = af_snap.campaign_id.clone();
                    }
                    if rt.active_drop_campaign_name.is_none() {
                        rt.active_drop_campaign_name = af_snap.campaign_name.clone();
                    }
                    let was_watching = rt.is_watching;
                    rt.is_watching = selected_slots.contains(af_cid);
                    if rt.is_watching && !was_watching {
                        rt.watching_since = Some(now_ts);
                        newly_assigned_spade_logins.push(af_login.clone());
                    }
                    if !rt.irc_joined && irc_desired_set.contains(&af_login.to_lowercase()) {
                        rt.irc_connecting = true;
                    }
                }
            }
        }
    }

    // Log technical Slot 1 / Slot 2 Spade broadcast_id transitions only in Debug Mode
    if state.is_debug_mode() {
        if new_slot_1 != prev_slot_1 {
            let (msg, ch_login) = match &new_slot_1 {
                Some(login) => {
                    let bid = login_to_broadcast
                        .get(login)
                        .map(String::as_str)
                        .unwrap_or("?");
                    (
                        i18n::log_spade_slot_active(lang, 1, login, bid),
                        Some(login.clone()),
                    )
                }
                None => (i18n::log_spade_slot_freed(lang, 1), None),
            };
            slot_transition_logs.push(LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: now,
                category: LogCategory::System,
                channel_login: ch_login,
                message: msg,
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: true,
            });
        }
        if new_slot_2 != prev_slot_2 {
            let (msg, ch_login) = match &new_slot_2 {
                Some(login) => {
                    let bid = login_to_broadcast
                        .get(login)
                        .map(String::as_str)
                        .unwrap_or("?");
                    (
                        i18n::log_spade_slot_active(lang, 2, login, bid),
                        Some(login.clone()),
                    )
                }
                None => (i18n::log_spade_slot_freed(lang, 2), None),
            };
            slot_transition_logs.push(LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: now,
                category: LogCategory::System,
                channel_login: ch_login,
                message: msg,
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: true,
            });
        }
    }

    if newly_detected_drops_conflict {
        if let (Some(s1), Some(s2)) = conflict_s1_s2 {
            slot_transition_logs.push(LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: now,
                category: LogCategory::Drops,
                channel_login: None,
                message: i18n::log_drops_conflict_detected(lang, &s1, &s2),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            });
        }
    }

    // Fire an immediate Spade heartbeat for any newly assigned slot without waiting 60s
    if !paused && !newly_assigned_spade_logins.is_empty() {
        let app_clone = app.clone();
        tokio::spawn(async move {
            send_immediate_spade_for_logins(&app_clone, newly_assigned_spade_logins).await;
        });
    }

    for entry in slot_transition_logs {
        if state.push_log(entry.clone()).await {
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
        }
    }

    if let Some(login) = newly_loaned_login {
        let entry = LogEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            category: LogCategory::Points,
            channel_login: Some(login.clone()),
            message: i18n::log_watch_streak_started(lang, WATCH_STREAK_LOAN_MINUTES, &login),
            giveaway_command: None,
            giveaway_auto_sent: None,
            is_debug: false,
        };
        state.push_log(entry.clone()).await;
        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    }

    // Push desired channel sets to Hermes & single multiplexed IRC WebSocket
    if let Some(tx) = state.hermes_cmd_tx.read().await.clone() {
        let _ = tx
            .send(RealtimeCommand::SyncChannels {
                enabled_channels: hermes_enabled,
                live_channels: hermes_live,
            })
            .await;
    }
    if let Some(tx) = state.irc_cmd_tx.read().await.clone() {
        let _ = tx.send(IrcCommand::SyncChannels(irc_desired.clone())).await;
    }

    let chats_count = if paused || !has_session {
        0
    } else {
        state.irc_joined_count().await
    };
    let _ = refresh_tray_state(app, lang, paused, watching_count, chats_count);
    emit_if_window_open(app, EVENT_STATE_CHANGED, ());
}

/// Immediately sends a Spade `minute-watched` beacon for newly assigned watching slots
/// (refreshing fresh `broadcast_id` & `game` first) so switching slots or resolving a Drops
/// conflict begins crediting Drops & points right away instead of waiting for the next 60s tick.
pub(crate) async fn send_immediate_spade_for_logins(app: &RuntimeContext, logins: Vec<String>) {
    let state = app.state();
    if state.paused.load(Ordering::Relaxed) || logins.is_empty() {
        return;
    }
    let Some(session) = state.session.read().await.clone() else {
        return;
    };

    if let Ok(fresh_streams) = state.gql.fetch_active_stream_metadata(&session, &logins).await {
        let mut rt_map = state.channels_runtime.write().await;
        for snap in fresh_streams {
            if let Some(entry) = rt_map.get_mut(&snap.channel_id) {
                if snap.is_live && snap.broadcast_id.is_some() {
                    entry.is_live = true;
                    entry.broadcast_id = snap.broadcast_id;
                    entry.game_id = snap.game_id;
                    entry.game_name = snap.game_name;
                }
            }
        }
    }

    struct ImmediateTarget {
        slot_num: u8,
        channel_id: String,
        broadcast_id: String,
        login: String,
        game_id: Option<String>,
        game_name: Option<String>,
        drops_focus: bool,
        hidden: bool,
    }

    let targets: Vec<ImmediateTarget> = {
        let s1 = state.slot_1.read().await.clone();
        let s2 = state.slot_2.read().await.clone();
        let selected_drops = state.selected_drops_channel.read().await.clone();
        let rt_map = state.channels_runtime.read().await;

        let s1_drops = s1
            .as_deref()
            .and_then(|l| rt_map.values().find(|r| r.login.eq_ignore_ascii_case(l)))
            .map(|r| r.has_active_drops)
            .unwrap_or(false);
        let s2_drops = s2
            .as_deref()
            .and_then(|l| rt_map.values().find(|r| r.login.eq_ignore_ascii_case(l)))
            .map(|r| r.has_active_drops)
            .unwrap_or(false);

        rt_map
            .values()
            .filter(|rt| {
                rt.is_watching
                    && rt.is_live
                    && rt.broadcast_id.is_some()
                    && logins.iter().any(|l| l.eq_ignore_ascii_case(&rt.login))
            })
            .map(|rt| {
                let slot_num = if s1
                    .as_deref()
                    .map(|l| l.eq_ignore_ascii_case(&rt.login))
                    .unwrap_or(false)
                {
                    1
                } else {
                    2
                };
                let other_drops = if slot_num == 1 { s2_drops } else { s1_drops };
                let focus = compute_spade_focus(
                    slot_num,
                    &rt.login,
                    rt.has_active_drops,
                    other_drops,
                    selected_drops.as_deref(),
                );
                ImmediateTarget {
                    slot_num,
                    channel_id: rt.channel_id.clone(),
                    broadcast_id: rt.broadcast_id.clone().unwrap_or_default(),
                    login: rt.login.clone(),
                    game_id: rt.game_id.clone(),
                    game_name: rt.game_name.clone(),
                    drops_focus: focus.drops_focus,
                    hidden: focus.hidden,
                }
            })
            .collect()
    };

    let hls_focus_channel_id = select_single_hls_target(&state)
        .await
        .map(|(cid, _, _, _, _)| cid);

    let lang = state.lang();
    for t in targets {
        // Only open/attach Usher HLS on the single Drops-focused slot (never 2 simultaneous HLS streams)
        let hls_opt = if hls_focus_channel_id.as_deref() == Some(t.channel_id.as_str()) {
            ensure_hls_session_for_slot(
                app,
                &session,
                &t.channel_id,
                &t.login,
                &t.broadcast_id,
            )
            .await
        } else {
            None
        };

        // Stagger Slot 1 and Slot 2 Spade beacons by 15s (the 1s cadence loop will fire Slot 2 at +15s)
        {
            let global_last = state.spade_last_global_sent.read().await;
            if let Some((ref prev_ch, ts)) = *global_last {
                if prev_ch != &t.channel_id && ts.elapsed() < SPADE_SLOT_STAGGER {
                    continue;
                }
            }
        }

        // Enforce strict >= 59s per-channel cadence so Twitch never rejects duplicate minutes
        {
            let mut last_map = state.spade_last_sent_at.write().await;
            if last_map
                .get(&t.channel_id)
                .map(|ts| ts.elapsed() < SPADE_MIN_CADENCE_GUARD)
                .unwrap_or(false)
            {
                continue;
            }
            let now_inst = Instant::now();
            last_map.insert(t.channel_id.clone(), now_inst);
            *state.spade_last_global_sent.write().await = Some((t.channel_id.clone(), now_inst));
        }

        match state
            .spade
            .send_minute_watched(SpadeMinuteWatchedParams {
                channel_id: &t.channel_id,
                broadcast_id: &t.broadcast_id,
                channel_login: &t.login,
                user_id: &session.user_id,
                user_login: &session.login,
                client_id: &session.client_id,
                access_token: Some(&session.access_token),
                game_id: t.game_id.as_deref(),
                game_name: t.game_name.as_deref(),
                client_session_id: hls_opt.as_ref().map(|h| h.client_session_id.as_str()),
                page_session_id: hls_opt.as_ref().map(|h| h.page_session_id.as_str()),
                play_session_id: hls_opt.as_ref().map(|h| h.play_session_id.as_str()),
                quality: hls_opt.as_ref().map(|h| h.quality.as_str()),
                hidden: t.hidden,
            })
            .await
        {
            Ok(send_res) => {
                let confirm_key = format!(
                    "{}::{}::{}::{}::{}",
                    t.slot_num,
                    t.login,
                    t.broadcast_id,
                    t.game_id.as_deref().unwrap_or("-"),
                    t.drops_focus
                );
                {
                    let mut seen = state.spade_confirmed_broadcasts.write().await;
                    seen.insert(confirm_key);
                }
                if state.is_debug_mode() {
                    let msg = i18n::log_spade_detailed(
                        lang,
                        t.slot_num,
                        &t.login,
                        &t.broadcast_id,
                        t.game_name.as_deref(),
                        t.game_id.as_deref(),
                        t.drops_focus,
                        send_res.status_code,
                    );
                    let entry = LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::System,
                        channel_login: Some(t.login.clone()),
                        message: msg,
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: true,
                    };
                    if state.push_log(entry.clone()).await {
                        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                    }

                    let debug_entry = LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::Drops,
                        channel_login: Some(t.login.clone()),
                        message: i18n::log_spade_debug(
                            lang,
                            t.slot_num,
                            &t.login,
                            send_res.content_type,
                            send_res.status_code,
                            &send_res.decoded_json,
                        ),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: true,
                    };
                    if state.push_log(debug_entry.clone()).await {
                        emit_if_window_open(
                            app,
                            EVENT_LOG_ADDED,
                            LogAddedPayload { entry: debug_entry },
                        );
                    }
                }
            }
            Err(err) => {
                state.spade_last_sent_at.write().await.remove(&t.channel_id);
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Error,
                    channel_login: Some(t.login.clone()),
                    message: i18n::log_spade_error(lang, &t.login, &err.to_string()),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                };
                state.push_log(entry.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
        }
    }
}

async fn handle_hermes_event(app: &RuntimeContext, event: RealtimeEvent) {
    let state = app.state();
    let session = state.session.read().await.clone();

    match event {
        RealtimeEvent::Connected => {
            state.hermes_connected.store(true, Ordering::Relaxed);
            let is_reconnect = state.hermes_ever_connected.swap(true, Ordering::Relaxed);
            if state.is_debug_mode() {
                let lang = state.lang();
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::System,
                    channel_login: None,
                    message: i18n::log_hermes_connected(lang, is_reconnect),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: true,
                };
                if state.push_log(entry.clone()).await {
                    emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                }
            }
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        RealtimeEvent::Disconnected(reason) => {
            let was_connected = state.hermes_connected.swap(false, Ordering::Relaxed);
            if (was_connected || state.hermes_ever_connected.load(Ordering::Relaxed))
                && state.is_debug_mode()
            {
                let lang = state.lang();
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::System,
                    channel_login: None,
                    message: i18n::log_hermes_disconnected(lang, &reason),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: true,
                };
                if state.push_log(entry.clone()).await {
                    emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                }
            }
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        RealtimeEvent::StreamUp { channel_id } => {
            if let Some(session) = session {
                // Immediately refresh live metadata + broadcast_id for this channel
                let login = state
                    .channels_runtime
                    .read()
                    .await
                    .get(&channel_id)
                    .map(|c| c.login.clone());
                if let Some(login) = login {
                    if let Ok(snaps) = state.gql.fetch_channels_batch(&session, &[login.clone()]).await {
                        if let Some(snap) = snaps.into_iter().next() {
                            let now = Utc::now();
                            {
                                let mut rt = state.channels_runtime.write().await;
                                if let Some(entry) = rt.get_mut(&channel_id) {
                                    if entry.broadcast_id != snap.broadcast_id {
                                        entry.watch_streak_watched_minutes = 0;
                                        entry.watch_streak_loan_active = false;
                                        entry.watching_since = None;
                                        entry.watching_accumulated_secs = 0;
                                        if entry.irc_joined {
                                            entry.irc_since = Some(now.timestamp());
                                        } else {
                                            entry.irc_since = None;
                                        }
                                        entry.irc_accumulated_secs = 0;
                                    }
                                    entry.is_live = true;
                                    entry.broadcast_id = snap.broadcast_id;
                                    entry.game_id = snap.game_id;
                                    entry.game_name = snap.game_name.clone();
                                    entry.title = snap.title.clone();
                                    entry.viewer_count = snap.viewer_count;
                                    entry.has_drops_tag = snap.has_drops_tag;
                                }
                            }
                            let lang = state.lang();
                            let entry = LogEntry {
                                id: uuid::Uuid::new_v4().to_string(),
                                timestamp: now,
                                category: LogCategory::LiveStatus,
                                channel_login: Some(login.clone()),
                                message: i18n::log_stream_online_realtime(lang, &snap.display_name),
                                giveaway_command: None,
                                giveaway_auto_sent: None,
                                is_debug: false,
                            };
                            state.push_log(entry.clone()).await;
                            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });

                            let mut d_ev = DiscordDispatchEvent::new(
                                WebhookEventType::ChannelOnline,
                                DiscordEventSource::MainChannel,
                            );
                            d_ev.channel_login = Some(login.clone());
                            d_ev.game_name = snap.game_name;
                            d_ev.stream_title = snap.title;
                            d_ev.viewer_count = snap.viewer_count;
                            state.dispatch_discord(d_ev);

                            sync_all_sockets_and_slots(app).await;
                            let app_clone = app.clone();
                            let sess_clone = session.clone();
                            tokio::spawn(async move {
                                refresh_drops_and_autoclaim(&app_clone, &sess_clone).await;
                            });
                        }
                    }
                }
            }
        }
        RealtimeEvent::StreamDown { channel_id } => {
            let login = {
                let mut rt = state.channels_runtime.write().await;
                if let Some(entry) = rt.get_mut(&channel_id) {
                    entry.is_live = false;
                    entry.is_watching = false;
                    entry.broadcast_id = None;
                    entry.has_drops_tag = false;
                    entry.has_active_drops = false;
                    entry.active_drop_campaign_id = None;
                    entry.active_drop_campaign_name = None;
                    entry.active_drop_is_account_connected = false;
                    entry.active_drop_requires_account_link = false;
                    entry.active_drop_account_link_url = None;
                    entry.watch_streak_watched_minutes = 0;
                    entry.watch_streak_loan_active = false;
                    entry.watching_since = None;
                    entry.watching_accumulated_secs = 0;
                    entry.irc_since = None;
                    entry.irc_accumulated_secs = 0;
                    Some(entry.login.clone())
                } else {
                    None
                }
            };
            if let Some(login) = login {
                let lang = state.lang();
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::LiveStatus,
                    channel_login: Some(login.clone()),
                    message: i18n::log_stream_offline(lang, &login, true),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                };
                state.push_log(entry.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });

                let mut d_ev = DiscordDispatchEvent::new(
                    WebhookEventType::ChannelOffline,
                    DiscordEventSource::MainChannel,
                );
                d_ev.channel_login = Some(login.clone());
                state.dispatch_discord(d_ev);

                let is_af_channel = state
                    .auto_farm
                    .read()
                    .await
                    .channel_id
                    .as_deref()
                    == Some(channel_id.as_str());
                sync_all_sockets_and_slots(app).await;
                if is_af_channel {
                    let app_clone = app.clone();
                    tokio::spawn(async move {
                        rotate_auto_farm_channel(&app_clone, Some(login)).await;
                    });
                }
            }
        }
        RealtimeEvent::ViewerCount { channel_id, viewers } => {
            if let Some(entry) = state.channels_runtime.write().await.get_mut(&channel_id) {
                entry.viewer_count = Some(viewers);
            }
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        RealtimeEvent::PointsEarned {
            channel_id,
            new_balance,
            delta,
            reason_code,
        } => {
            let now = Utc::now();
            let login = {
                let mut rt = state.channels_runtime.write().await;
                if let Some(entry) = rt.get_mut(&channel_id) {
                    entry.points_balance = Some(new_balance);
                    entry.points_updated_at = Some(now);
                    if delta > 0 {
                        entry.points_session_gain += delta as u64;
                    }
                    entry.login.clone()
                } else {
                    channel_id.clone()
                }
            };
            {
                let mut cache = state.cache.write().await;
                let c = cache.channels.entry(channel_id).or_default();
                c.points_balance = Some(new_balance);
                c.points_updated_at = Some(now);
                let _ = state.storage.save_state_cache(&cache);
            }
            if delta > 0 {
                let lang = state.lang();
                state
                    .record_stat(|s| s.points_earned += delta as u64)
                    .await;
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: now,
                    category: LogCategory::Points,
                    channel_login: Some(login.clone()),
                    message: i18n::log_points_earned(lang, delta, &login, &reason_code, new_balance),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                };
                state.push_log(entry.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });

                if reason_code.eq_ignore_ascii_case("WATCH_STREAK") {
                    let mut d_ev = DiscordDispatchEvent::new(
                        WebhookEventType::WatchStreak,
                        DiscordEventSource::MainChannel,
                    );
                    d_ev.channel_login = Some(login.clone());
                    d_ev.amount_label = Some(format!("+{delta} pts"));
                    d_ev.balance = Some(new_balance);
                    state.dispatch_discord(d_ev);
                }
            }
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        RealtimeEvent::BonusChestAvailable {
            channel_id,
            claim_id,
        } => {
            if let Some(session) = session {
                claim_bonus_chest_if_enabled(app, &session, &channel_id, &claim_id).await;
            }
        }
        RealtimeEvent::DropProgress {
            drop_id,
            current_minutes,
            required_minutes,
        } => {
            let lang = state.lang();
            if state.is_debug_mode() {
                let progress_log = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Drops,
                    channel_login: None,
                    message: i18n::log_hermes_drop_progress(
                        lang,
                        &drop_id,
                        current_minutes,
                        required_minutes,
                    ),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: true,
                };
                if state.push_log(progress_log.clone()).await {
                    emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry: progress_log });
                }
            }

            let (found, reached_full_without_instance) = {
                let mut drops = state.drops.write().await;
                if let Some(d) = drops.iter_mut().find(|d| d.drop_id == drop_id) {
                    d.current_minutes = current_minutes;
                    if required_minutes > 0 {
                        d.required_minutes = required_minutes;
                    }
                    let full_missing_id = !d.is_claimed
                        && d.required_minutes > 0
                        && d.current_minutes >= d.required_minutes
                        && d.drop_instance_id.is_none();
                    (true, full_missing_id)
                } else {
                    (false, false)
                }
            };

            emit_if_window_open(app, EVENT_STATE_CHANGED, ());

            if (!found || reached_full_without_instance) && session.is_some() {
                let sess = session.unwrap();
                if !found && state.is_debug_mode() {
                    let entry = LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::Drops,
                        channel_login: None,
                        message: i18n::log_drop_progress_unknown_reload(
                            lang,
                            &drop_id,
                            current_minutes,
                            required_minutes,
                        ),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: true,
                    };
                    if state.push_log(entry.clone()).await {
                        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                    }
                }
                refresh_drops_and_autoclaim(app, &sess).await;
            }
        }
        RealtimeEvent::DropClaimReady {
            drop_id,
            drop_instance_id,
        } => {
            let lang = state.lang();
            if state.is_debug_mode() {
                let claim_log = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Drops,
                    channel_login: None,
                    message: i18n::log_hermes_drop_claim_ready(lang, &drop_id, &drop_instance_id),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: true,
                };
                if state.push_log(claim_log.clone()).await {
                    emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry: claim_log });
                }
            }

            let found = {
                let mut drops = state.drops.write().await;
                if let Some(d) = drops.iter_mut().find(|d| d.drop_id == drop_id) {
                    d.drop_instance_id = Some(drop_instance_id.clone());
                    if d.required_minutes > 0 {
                        d.current_minutes = d.required_minutes;
                    }
                    true
                } else {
                    false
                }
            };
            if let Some(session) = session {
                if found {
                    let claimed_any = claim_ready_drops_if_enabled(app, &session).await;
                    if claimed_any {
                        refresh_drops_and_autoclaim(app, &session).await;
                    }
                } else {
                    // Drop was not in local list yet: reload full inventory so it appears and gets auto-claimed
                    refresh_drops_and_autoclaim(app, &session).await;
                    // Fallback: if auto-claim is enabled and the drop still wasn't claimed via inventory, claim directly
                    let auto_claim = state.config.read().await.watching.auto_claim_drops;
                    let still_unclaimed = !state
                        .drops
                        .read()
                        .await
                        .iter()
                        .any(|d| d.drop_id == drop_id && d.is_claimed);
                    if auto_claim && still_unclaimed {
                        let lang = state.lang();
                        match state.gql.claim_drop_reward(&session, &drop_instance_id).await {
                            Ok(true) => {
                                state.record_stat(|s| s.drops_claimed += 1).await;
                                let msg = i18n::log_drop_claimed(
                                    lang,
                                    &drop_id,
                                    i18n::drop_fallback_game(lang),
                                );
                                let entry = LogEntry {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    timestamp: Utc::now(),
                                    category: LogCategory::Drops,
                                    channel_login: None,
                                    message: msg,
                                    giveaway_command: None,
                                    giveaway_auto_sent: None,
                                    is_debug: false,
                                };
                                state.push_log(entry.clone()).await;
                                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                                crate::push_notify::dispatch_push_notification(
                                    app,
                                    crate::push_notify::PushNotificationEvent::DropClaimed {
                                        benefit_name: drop_id.clone(),
                                        game_name: i18n::drop_fallback_game(lang).to_string(),
                                        channel: None,
                                    },
                                );
                                refresh_drops_and_autoclaim(app, &session).await;
                            }
                            Ok(false) => {}
                            Err(err) => {
                                let entry = LogEntry {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    timestamp: Utc::now(),
                                    category: LogCategory::Error,
                                    channel_login: None,
                                    message: i18n::log_drop_claim_failed(
                                        lang,
                                        &drop_id,
                                        &err.to_string(),
                                    ),
                                    giveaway_command: None,
                                    giveaway_auto_sent: None,
                                    is_debug: false,
                                };
                                state.push_log(entry.clone()).await;
                                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                            }
                        }
                    }
                }
            }
        }
        RealtimeEvent::RaidUpdate {
            channel_id,
            raid_id,
            target_login,
        } => {
            if let Some(session) = session {
                handle_raid_if_enabled(app, &session, &channel_id, &raid_id, &target_login).await;
            }
        }
        RealtimeEvent::MomentAvailable {
            channel_id,
            moment_id,
        } => {
            if let Some(session) = session {
                handle_moment_if_enabled(app, &session, &channel_id, &moment_id).await;
            }
        }
    }
}

async fn handle_irc_event(
    app: &RuntimeContext,
    detector: &Arc<Mutex<GiveawayDetector>>,
    irc_cmd_tx: &mpsc::Sender<IrcCommand>,
    event: IrcEvent,
) {
    let state = app.state();

    match event {
        IrcEvent::Connected => {
            state.irc_connected.store(true, Ordering::Relaxed);
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        IrcEvent::Authenticated(user_login) => {
            state.irc_connected.store(true, Ordering::Relaxed);
            state.irc_keepalive_logged.store(false, Ordering::Relaxed);
            let lang = state.lang();
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::System,
                channel_login: None,
                message: i18n::log_irc_authenticated(lang, &user_login),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            state.push_log(entry.clone()).await;
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        IrcEvent::KeepalivePong {
            joined_count,
            rtt_ms,
        } => {
            if state.is_debug_mode()
                && !state.irc_keepalive_logged.swap(true, Ordering::Relaxed)
            {
                let lang = state.lang();
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::System,
                    channel_login: None,
                    message: i18n::log_irc_keepalive_ok(lang, joined_count, rtt_ms),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: true,
                };
                if state.push_log(entry.clone()).await {
                    emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                }
            }
        }
        IrcEvent::AuthFailed(reason) => {
            state.irc_connected.store(false, Ordering::Relaxed);
            let now_ts = Utc::now().timestamp();
            for rt in state.channels_runtime.write().await.values_mut() {
                if rt.irc_joined {
                    if let Some(since) = rt.irc_since.take() {
                        rt.irc_accumulated_secs += (now_ts - since).max(0) as u64;
                    }
                }
                rt.irc_joined = false;
                rt.irc_connecting = false;
            }
            let lang = state.lang();
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: None,
                message: i18n::log_irc_auth_failed(lang, &reason),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            state.push_log(entry.clone()).await;
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            let paused = state.paused.load(Ordering::Relaxed);
            let watching = state.watching_count().await;
            let _ = refresh_tray_state(app, lang, paused, watching, 0);
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        IrcEvent::Disconnected(reason) => {
            state.irc_connected.store(false, Ordering::Relaxed);
            state.irc_keepalive_logged.store(false, Ordering::Relaxed);
            state.irc_chatters_verified_channels.write().await.clear();
            let now_ts = Utc::now().timestamp();
            for rt in state.channels_runtime.write().await.values_mut() {
                if rt.irc_joined {
                    if let Some(since) = rt.irc_since.take() {
                        rt.irc_accumulated_secs += (now_ts - since).max(0) as u64;
                    }
                }
                rt.irc_joined = false;
                rt.irc_connecting = false;
            }
            let lang = state.lang();
            if reason != "No active IRC channels" && reason != "Session updated" {
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Error,
                    channel_login: None,
                    message: i18n::log_irc_disconnected(lang, &reason),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                };
                state.push_log(entry.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
            let paused = state.paused.load(Ordering::Relaxed);
            let watching = state.watching_count().await;
            let _ = refresh_tray_state(app, lang, paused, watching, 0);
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        IrcEvent::JoinQueued(ch) => {
            for rt in state.channels_runtime.write().await.values_mut() {
                if rt.login.eq_ignore_ascii_case(&ch) && !rt.irc_joined {
                    rt.irc_connecting = true;
                }
            }
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        IrcEvent::Joined(ch) => {
            let now_ts = Utc::now().timestamp();
            let mut newly_confirmed = false;
            for rt in state.channels_runtime.write().await.values_mut() {
                if rt.login.eq_ignore_ascii_case(&ch) {
                    if !rt.irc_joined {
                        rt.irc_since = Some(now_ts);
                        newly_confirmed = true;
                    }
                    rt.irc_joined = true;
                    rt.irc_connecting = false;
                }
            }
            let lang = state.lang();
            if newly_confirmed {
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::System,
                    channel_login: Some(ch.clone()),
                    message: i18n::log_irc_joined_channel(lang, &ch),
                    giveaway_command: None,
                    giveaway_auto_sent: None,
                    is_debug: false,
                };
                state.push_log(entry.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
            let paused = state.paused.load(Ordering::Relaxed);
            let watching = state.watching_count().await;
            let chats = state.irc_joined_count().await;
            let _ = refresh_tray_state(app, lang, paused, watching, chats);
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        IrcEvent::Parted(ch) => {
            state
                .irc_chatters_verified_channels
                .write()
                .await
                .remove(&ch.to_lowercase());
            let now_ts = Utc::now().timestamp();
            for rt in state.channels_runtime.write().await.values_mut() {
                if rt.login.eq_ignore_ascii_case(&ch) {
                    if rt.irc_joined {
                        if let Some(since) = rt.irc_since.take() {
                            rt.irc_accumulated_secs += (now_ts - since).max(0) as u64;
                        }
                    }
                    rt.irc_joined = false;
                    rt.irc_connecting = false;
                }
            }
            let lang = state.lang();
            let paused = state.paused.load(Ordering::Relaxed);
            let watching = state.watching_count().await;
            let chats = state.irc_joined_count().await;
            let _ = refresh_tray_state(app, lang, paused, watching, chats);
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        IrcEvent::ServerParted(ch) => {
            state
                .irc_chatters_verified_channels
                .write()
                .await
                .remove(&ch.to_lowercase());
            let now_ts = Utc::now().timestamp();
            for rt in state.channels_runtime.write().await.values_mut() {
                if rt.login.eq_ignore_ascii_case(&ch) {
                    if rt.irc_joined {
                        if let Some(since) = rt.irc_since.take() {
                            rt.irc_accumulated_secs += (now_ts - since).max(0) as u64;
                        }
                    }
                    rt.irc_joined = false;
                    rt.irc_connecting = true;
                }
            }
            let lang = state.lang();
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: Some(ch.clone()),
                message: i18n::log_irc_server_parted(lang, &ch),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            if state.push_log(entry.clone()).await {
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
            let paused = state.paused.load(Ordering::Relaxed);
            let watching = state.watching_count().await;
            let chats = state.irc_joined_count().await;
            let _ = refresh_tray_state(app, lang, paused, watching, chats);
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        IrcEvent::PrivMsg {
            channel,
            user_id,
            username,
            text,
            emotes,
            is_privileged_announcer,
        } => {
            if state.paused.load(Ordering::Relaxed) {
                return;
            }

            // Detect whole-word `@<own_login>` / `<own_login>` mentions in main-channel chats
            if let Some(own_login) = state.auth.read().await.login.clone() {
                if detect_chat_mention(&text, &own_login, &username) {
                    let lang = state.lang();
                    let entry = LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::Giveaways,
                        channel_login: Some(channel.clone()),
                        message: i18n::log_chat_mention(lang, &channel, &username, &text),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: false,
                    };
                    state.push_log(entry.clone()).await;
                    emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });

                    let mut d_ev = DiscordDispatchEvent::new(
                        WebhookEventType::ChatMention,
                        DiscordEventSource::MainChannel,
                    );
                    d_ev.channel_login = Some(channel.clone());
                    d_ev.mention_sender = Some(username.clone());
                    d_ev.mention_message = Some(text.clone());
                    state.dispatch_discord(d_ev);

                    if crate::push_notify::detect_giveaway_win_message(
                        &text,
                        &own_login,
                        &username,
                    ) {
                        let mut win_ev = DiscordDispatchEvent::new(
                            WebhookEventType::GiveawayWon,
                            DiscordEventSource::MainChannel,
                        );
                        win_ev.channel_login = Some(channel.clone());
                        win_ev.mention_sender = Some(username.clone());
                        win_ev.mention_message = Some(text.clone());
                        state.dispatch_discord(win_ev);

                        crate::push_notify::dispatch_push_notification(
                            app,
                            crate::push_notify::PushNotificationEvent::GiveawayWon {
                                channel: channel.clone(),
                                sender: username.clone(),
                                message: text.clone(),
                            },
                        );
                    }
                }
            }

            let (g_cfg, ch_auto_override) = {
                let cfg = state.config.read().await;
                let ch = cfg
                    .channels
                    .iter()
                    .find(|c| c.login.eq_ignore_ascii_case(&channel));
                match ch {
                    Some(c) if c.is_enabled() && c.giveaway_monitor => {
                        (cfg.giveaways.clone(), c.giveaway_auto_send)
                    }
                    _ => return,
                }
            };

            let trigger = {
                let mut det = detector.lock().await;
                det.process_message_v2(
                    &channel,
                    &user_id,
                    &text,
                    &emotes,
                    is_privileged_announcer,
                    &g_cfg,
                    Instant::now(),
                )
            };

            let Some(trig) = trigger else {
                return;
            };

            // Dispatch Discord Webhook alert for main-channel giveaway detection
            {
                let (stream_title, game_name, viewer_count) = {
                    let rt = state.channels_runtime.read().await;
                    rt.values()
                        .find(|c| c.login.eq_ignore_ascii_case(&trig.channel_login))
                        .map(|c| (c.title.clone(), c.game_name.clone(), c.viewer_count))
                        .unwrap_or((None, None, None))
                };
                let mut d_ev = DiscordDispatchEvent::new(
                    WebhookEventType::GiveawayDetected,
                    DiscordEventSource::MainChannel,
                );
                d_ev.channel_login = Some(trig.channel_login.clone());
                d_ev.command = Some(trig.command.clone());
                d_ev.confidence = Some(trig.confidence);
                d_ev.unique_users = Some(trig.unique_users);
                d_ev.stream_title = stream_title;
                d_ev.game_name = game_name;
                d_ev.viewer_count = viewer_count;
                d_ev.mention_sender = Some(username.clone());
                d_ev.mention_message = Some(text.clone());
                state.dispatch_discord(d_ev);

                crate::push_notify::dispatch_push_notification(
                    app,
                    crate::push_notify::PushNotificationEvent::GiveawayDetected {
                        channel: trig.channel_login.clone(),
                        command: trig.command.clone(),
                        unique_users: trig.unique_users,
                    },
                );
            }

            let lang = state.lang();
            let base_auto_send = ch_auto_override.unwrap_or(g_cfg.auto_send_global);
            // Safety: on main channels, plain words without `!` require explicit opt-in (`auto_send_plain_words`).
            let want_auto_send = if trig.is_plain_word {
                base_auto_send && g_cfg.auto_send_plain_words
            } else {
                base_auto_send
            };
            let can_chat_edit = state.auth.read().await.has_chat_edit;
            let will_auto_send = want_auto_send && can_chat_edit;

            if want_auto_send && !can_chat_edit {
                let warn = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Error,
                    channel_login: Some(trig.channel_login.clone()),
                    message: i18n::log_giveaway_missing_scope(
                        lang,
                        &trig.command,
                        &trig.channel_login,
                    ),
                    giveaway_command: Some(trig.command.clone()),
                    giveaway_auto_sent: Some(false),
                    is_debug: false,
                };
                state.push_log(warn.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry: warn });
            }

            // Record detection stats & recent giveaway history
            let record_id = uuid::Uuid::new_v4().to_string();
            {
                let today = Utc::now().format("%Y-%m-%d").to_string();
                let mut stats = state.stats.write().await;
                stats.totals.giveaways_detected += 1;
                stats.daily.entry(today.clone()).or_default().giveaways_detected += 1;
                if will_auto_send {
                    stats.totals.giveaways_participated += 1;
                    stats
                        .daily
                        .entry(today)
                        .or_default()
                        .giveaways_participated += 1;
                }
                stats.recent_giveaways.insert(
                    0,
                    GiveawayRecord {
                        id: record_id.clone(),
                        timestamp: Utc::now(),
                        channel_login: trig.channel_login.clone(),
                        command: trig.command.clone(),
                        unique_users: trig.unique_users,
                        auto_sent: will_auto_send,
                        irc_status: if will_auto_send {
                            "scheduled".to_string()
                        } else {
                            "manual".to_string()
                        },
                    },
                );
                stats.recent_giveaways.truncate(MAX_RECENT_GIVEAWAYS);
                let _ = state.storage.save_stats(&stats);
            }

            if will_auto_send {
                let jitter_ms = compute_jitter_ms(g_cfg.jitter_min_ms, g_cfg.jitter_max_ms);
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Giveaways,
                    channel_login: Some(trig.channel_login.clone()),
                    message: i18n::log_giveaway_detected_auto(
                        lang,
                        &trig.channel_login,
                        &trig.command,
                        trig.unique_users,
                        jitter_ms as f64 / 1000.0,
                    ),
                    giveaway_command: Some(trig.command.clone()),
                    giveaway_auto_sent: Some(true),
                    is_debug: false,
                };
                state.push_log(entry.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                emit_if_window_open(app, EVENT_STATE_CHANGED, ());

                let irc_tx_clone = irc_cmd_tx.clone();
                let detector_clone = detector.clone();
                let app_clone = app.clone();
                let send_notifications = g_cfg.windows_notifications;

                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(jitter_ms)).await;
                    detector_clone.lock().await.record_auto_send(
                        &trig.channel_login,
                        &trig.command,
                        Instant::now(),
                    );
                    let _ = irc_tx_clone
                        .send(IrcCommand::SendPrivMsg {
                            channel: trig.channel_login.clone(),
                            message: trig.command.clone(),
                        })
                        .await;

                    let st = app_clone.state();
                    let cur_lang = st.lang();
                    if send_notifications {
                        let _ = send_giveaway_toast(
                            cur_lang,
                            &trig.channel_login,
                            &trig.command,
                            trig.unique_users,
                            true,
                        );
                    }

                    let mut stats = st.stats.write().await;
                    if let Some(rec) = stats.recent_giveaways.iter_mut().find(|r| r.id == record_id)
                    {
                        rec.irc_status = "sent".to_string();
                    }
                    let _ = st.storage.save_stats(&stats);
                    emit_if_window_open(&app_clone, EVENT_STATE_CHANGED, ());
                });
            } else {
                let entry = LogEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    timestamp: Utc::now(),
                    category: LogCategory::Giveaways,
                    channel_login: Some(trig.channel_login.clone()),
                    message: i18n::log_giveaway_detected_manual(
                        lang,
                        &trig.channel_login,
                        &trig.command,
                        trig.unique_users,
                    ),
                    giveaway_command: Some(trig.command.clone()),
                    giveaway_auto_sent: Some(false),
                    is_debug: false,
                };
                state.push_log(entry.clone()).await;
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                emit_if_window_open(app, EVENT_STATE_CHANGED, ());

                if g_cfg.windows_notifications {
                    let _ = send_giveaway_toast(
                        lang,
                        &trig.channel_login,
                        &trig.command,
                        trig.unique_users,
                        false,
                    );
                }
            }
        }
        IrcEvent::PrivMsgSent { channel, message } => {
            let lang = state.lang();
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Giveaways,
                channel_login: Some(channel.clone()),
                message: i18n::log_giveaway_privmsg_sent(lang, &message, &channel),
                giveaway_command: Some(message.clone()),
                giveaway_auto_sent: Some(true),
                is_debug: false,
            };
            state.push_log(entry.clone()).await;
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            let mut join_ev = DiscordDispatchEvent::new(
                WebhookEventType::GiveawayJoined,
                DiscordEventSource::MainChannel,
            );
            join_ev.channel_login = Some(channel.clone());
            join_ev.command = Some(message.clone());
            state.dispatch_discord(join_ev);

            crate::push_notify::dispatch_push_notification(
                app,
                crate::push_notify::PushNotificationEvent::GiveawayJoined {
                    channel,
                    command: message,
                },
            );
        }
        IrcEvent::UserState {
            channel,
            is_subscribed,
        } => {
            let mut changed = false;
            {
                let mut rt_map = state.channels_runtime.write().await;
                let mut cache = state.cache.write().await;
                for (ch_id, rt) in rt_map.iter_mut() {
                    if rt.login.eq_ignore_ascii_case(&channel) {
                        if rt.is_subscribed != is_subscribed {
                            rt.is_subscribed = is_subscribed;
                            if !is_subscribed {
                                rt.sub_tier = None;
                            }
                            let c = cache.channels.entry(ch_id.clone()).or_default();
                            c.is_subscribed = is_subscribed;
                            c.sub_tier = rt.sub_tier;
                            changed = true;
                        }
                    }
                }
                if changed {
                    let _ = state.storage.save_state_cache(&cache);
                }
            }
            if changed {
                let prio_sub = state.config.read().await.watching.prioritize_subscribed;
                if prio_sub {
                    sync_all_sockets_and_slots(app).await;
                } else {
                    emit_if_window_open(app, EVENT_STATE_CHANGED, ());
                }
            }
        }
        IrcEvent::Notice {
            channel,
            msg_id,
            message,
        } => {
            let lang = state.lang();
            let readable = i18n::describe_irc_notice(lang, msg_id.as_deref(), &message);
            let correlated_cmd = match channel.as_deref() {
                Some(ch) => detector
                    .lock()
                    .await
                    .recent_send_for_channel(ch, Instant::now())
                    .map(String::from),
                None => None,
            };

            if let Some(ref ch) = channel {
                if correlated_cmd.is_some() {
                    let mut stats = state.stats.write().await;
                    if let Some(rec) = stats
                        .recent_giveaways
                        .iter_mut()
                        .find(|r| r.channel_login.eq_ignore_ascii_case(ch))
                    {
                        rec.irc_status = msg_id
                            .clone()
                            .unwrap_or_else(|| "notice_error".to_string());
                    }
                    let _ = state.storage.save_stats(&stats);
                }
            }

            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: channel,
                message: match correlated_cmd {
                    Some(cmd) => format!("[{cmd}] {readable}"),
                    None => readable,
                },
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            state.push_log(entry.clone()).await;
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
    }
}

/// Periodically verifies real presence in Twitch's official `channel.chatters` list via public
/// Android GraphQL for joined IRC channels (up to 4 channels per 3-minute sweep, preferring
/// active watching slots and smaller rooms where Twitch returns the full chatter list).
///
/// - When our account is found in `chatters`: logs a one-time confirmation per channel in Logs.
/// - When Twitch returns the COMPLETE chatter list (`is_complete_list == true`) on a channel
///   that has been joined for >= 60s and our account is MISSING: logs a clear warning and triggers
///   a clean `IrcCommand::RejoinChannel` (`PART` + `JOIN`) to self-heal immediately.
async fn run_irc_chatters_presence_check(app: &RuntimeContext) {
    let state = app.state();
    if state.paused.load(Ordering::Relaxed) || !state.irc_connected.load(Ordering::Relaxed) {
        return;
    }
    let Some(session) = state.session.read().await.clone() else {
        return;
    };
    let own_login = session.login.trim().to_lowercase();
    if own_login.is_empty() {
        return;
    }

    let now_ts = Utc::now().timestamp();
    let targets: Vec<String> = {
        let rt_map = state.channels_runtime.read().await;
        let mut joined: Vec<(u8, u64, String)> = rt_map
            .values()
            .filter(|rt| {
                rt.irc_joined
                    && rt
                        .irc_since
                        .map(|since| now_ts - since >= 60)
                        .unwrap_or(false)
            })
            .map(|rt| {
                let rank = if rt.is_watching { 0u8 } else { 1u8 };
                let viewers = rt.viewer_count.unwrap_or(0);
                (rank, viewers, rt.login.to_lowercase())
            })
            .collect();
        // Prioritize active watching slots first, then smaller channels where chatters list is complete
        joined.sort_by_key(|(rank, viewers, _)| (*rank, *viewers));
        joined.into_iter().take(4).map(|(_, _, l)| l).collect()
    };

    if targets.is_empty() {
        return;
    }

    let lang = state.lang();
    let irc_tx = state.irc_cmd_tx.read().await.clone();

    for ch_login in targets {
        match state
            .gql
            .fetch_channel_chatters_presence(&ch_login, &own_login)
            .await
        {
            Ok(check) => {
                if check.user_present {
                    if state.is_debug_mode() {
                        let newly_verified = state
                            .irc_chatters_verified_channels
                            .write()
                            .await
                            .insert(ch_login.clone());
                        if newly_verified {
                            let entry = LogEntry {
                                id: uuid::Uuid::new_v4().to_string(),
                                timestamp: Utc::now(),
                                category: LogCategory::System,
                                channel_login: Some(ch_login.clone()),
                                message: i18n::log_irc_chatters_verified(
                                    lang,
                                    &ch_login,
                                    check.total_count,
                                ),
                                giveaway_command: None,
                                giveaway_auto_sent: None,
                                is_debug: true,
                            };
                            if state.push_log(entry.clone()).await {
                                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                            }
                        }
                    }
                } else if check.is_complete_list {
                    // Complete chatter list returned and our account is genuinely missing -> self-heal!
                    state
                        .irc_chatters_verified_channels
                        .write()
                        .await
                        .remove(&ch_login);
                    let entry = LogEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        timestamp: Utc::now(),
                        category: LogCategory::Error,
                        channel_login: Some(ch_login.clone()),
                        message: i18n::log_irc_chatters_missing_rejoin(
                            lang,
                            &ch_login,
                            check.total_count,
                        ),
                        giveaway_command: None,
                        giveaway_auto_sent: None,
                        is_debug: false,
                    };
                    if state.push_log(entry.clone()).await {
                        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
                    }
                    if let Some(ref tx) = irc_tx {
                        let _ = tx.send(IrcCommand::RejoinChannel(ch_login)).await;
                    }
                }
            }
            Err(err) => {
                tracing::debug!("ChannelChatters presence check skipped for #{ch_login}: {err}");
            }
        }
    }
}

/// Returns `true` when Auto-Farm is active and 100% of the targeted campaign's Drop items are claimed.
async fn is_auto_farm_campaign_completed(state: &AppState) -> bool {
    let Some(camp_id) = state.auto_farm.read().await.campaign_id.clone() else {
        return false;
    };
    let campaigns = state.active_campaigns.read().await;
    if campaigns
        .iter()
        .any(|c| c.id == camp_id && c.is_completed)
    {
        return true;
    }
    let drops = state.drops.read().await;
    let camp_items: Vec<_> = drops.iter().filter(|d| d.campaign_id == camp_id).collect();
    !camp_items.is_empty() && camp_items.iter().all(|d| d.is_claimed)
}

/// Starts Campaign Auto-Farm for `campaign_id`, automatically finding an eligible live channel
/// (from `allow.channels` or the game's Drops-enabled category), activating HLS + Spade + IRC
/// without permanently modifying the user's saved channels list, and enabling automatic rotation.
pub async fn start_campaign_auto_farm_internal(
    app: &RuntimeContext,
    campaign_id: &str,
) -> AppResult<DropsAutoFarmState> {
    let state = app.state();
    let lang = state.lang();
    let cid = campaign_id.trim();
    if cid.is_empty() {
        return Err(AppError::InvalidConfig(i18n::err_campaign_not_found(lang)));
    }
    let session = state
        .session
        .read()
        .await
        .clone()
        .ok_or_else(|| AppError::Auth(i18n::err_not_signed_in(lang)))?;

    // Resolve campaign metadata from active_campaigns or drops & enforce `is_farmable == true`
    let (camp_name, game_id, game_name, allowed_logins, allowed_ids) = {
        let campaigns = state.active_campaigns.read().await;
        let drops = state.drops.read().await;
        let matching_drops: Vec<_> = drops.iter().filter(|d| d.campaign_id == cid).collect();
        let has_farmable_drop = matching_drops.iter().any(|d| d.is_farmable);
        let all_drops_claimed =
            !matching_drops.is_empty() && matching_drops.iter().all(|d| d.is_claimed);

        if let Some(c) = campaigns.iter().find(|c| c.id == cid) {
            if c.is_completed || all_drops_claimed {
                return Err(AppError::InvalidConfig(
                    i18n::err_campaign_already_completed(lang),
                ));
            }
            if !c.is_farmable || (!matching_drops.is_empty() && !has_farmable_drop) {
                return Err(AppError::InvalidConfig(i18n::err_campaign_not_farmable(
                    lang,
                    c.campaign_type,
                    c.required_subs,
                )));
            }
            (
                if c.name.trim().is_empty() {
                    c.game_name.clone().unwrap_or_else(|| cid.to_string())
                } else {
                    c.name.clone()
                },
                c.game_id.clone(),
                c.game_name.clone(),
                c.allowed_channel_logins.clone(),
                c.allowed_channel_ids.clone(),
            )
        } else if let Some(d) = matching_drops.first() {
            if all_drops_claimed {
                return Err(AppError::InvalidConfig(
                    i18n::err_campaign_already_completed(lang),
                ));
            }
            if !has_farmable_drop {
                return Err(AppError::InvalidConfig(i18n::err_campaign_not_farmable(
                    lang,
                    d.campaign_type,
                    d.required_subs,
                )));
            }
            (
                if d.campaign_name.trim().is_empty() {
                    d.game_name.clone().unwrap_or_else(|| cid.to_string())
                } else {
                    d.campaign_name.clone()
                },
                d.game_id.clone(),
                d.game_name.clone(),
                d.allowed_channel_logins.clone(),
                d.allowed_channel_ids.clone(),
            )
        } else {
            return Err(AppError::InvalidConfig(i18n::err_campaign_not_found(lang)));
        }
    };

    // Clean up any previous temporary Auto-Farm channel before starting the new campaign
    cleanup_previous_temp_auto_farm_channel(&state).await;

    {
        let mut af = state.auto_farm.write().await;
        *af = DropsAutoFarmState {
            campaign_id: Some(cid.to_string()),
            campaign_name: Some(camp_name.clone()),
            game_name: game_name.clone(),
            channel_id: None,
            channel_login: None,
            channel_display_name: None,
            is_temporary_channel: false,
            waiting_for_live: true,
        };
    }

    // Attempt to find a live eligible channel right now (preferring already-live monitored channels first)
    let _ = select_and_activate_auto_farm_channel(
        app,
        &session,
        cid,
        &camp_name,
        game_id.as_deref(),
        game_name.as_deref(),
        &allowed_logins,
        &allowed_ids,
        None,
    )
    .await;

    let current = state.auto_farm.read().await.clone();
    Ok(current)
}

/// Stops Campaign Auto-Farm cleanly, removes any temporary channel from runtime/HLS without
/// touching the user's saved channels, and restores normal priority slot scheduling.
pub async fn stop_campaign_auto_farm_internal(app: &RuntimeContext, completed: bool) -> AppResult<()> {
    let state = app.state();
    let lang = state.lang();
    let prev = {
        let mut af = state.auto_farm.write().await;
        std::mem::take(&mut *af)
    };

    if let Some(ref temp_cid) = prev.channel_id {
        if prev.is_temporary_channel {
            state.channels_runtime.write().await.remove(temp_cid);
            state.hls_sessions.write().await.remove(temp_cid);
            state.spade_last_sent_at.write().await.remove(temp_cid);
        }
    }

    if let Some(camp_name) = prev.campaign_name {
        let msg = if completed {
            i18n::log_auto_farm_completed(lang, &camp_name)
        } else {
            i18n::log_auto_farm_stopped(lang, &camp_name)
        };
        let entry = LogEntry {
            id: uuid::Uuid::new_v4().to_string(),
            timestamp: Utc::now(),
            category: LogCategory::Drops,
            channel_login: prev.channel_login,
            message: msg,
            giveaway_command: None,
            giveaway_auto_sent: None,
            is_debug: false,
        };
        if state.push_log(entry.clone()).await {
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
        }
    }

    sync_all_sockets_and_slots(app).await;
    Ok(())
}

async fn cleanup_previous_temp_auto_farm_channel(state: &AppState) {
    let prev = state.auto_farm.read().await.clone();
    if prev.is_temporary_channel {
        if let Some(ref temp_cid) = prev.channel_id {
            let in_saved = state
                .config
                .read()
                .await
                .channels
                .iter()
                .any(|c| c.channel_id == *temp_cid);
            if !in_saved {
                state.channels_runtime.write().await.remove(temp_cid);
                state.hls_sessions.write().await.remove(temp_cid);
                state.spade_last_sent_at.write().await.remove(temp_cid);
            }
        }
    }
}

async fn select_and_activate_auto_farm_channel(
    app: &RuntimeContext,
    session: &StoredSession,
    campaign_id: &str,
    campaign_name: &str,
    game_id: Option<&str>,
    game_name: Option<&str>,
    allowed_logins: &[String],
    allowed_ids: &[String],
    offline_login: Option<&str>,
) -> bool {
    let state = app.state();
    let lang = state.lang();
    let exclude_list: Vec<String> = offline_login
        .map(|l| vec![l.to_lowercase()])
        .unwrap_or_default();

    // 1. Check if one of the user's already-configured live channels is eligible for this campaign
    let local_match: Option<crate::twitch::gql::DropsLiveCandidate> = {
        let cfg_channels = state.config.read().await.channels.clone();
        let rt_map = state.channels_runtime.read().await;
        let mut found = None;
        for ch in &cfg_channels {
            if exclude_list
                .iter()
                .any(|ex| ex.eq_ignore_ascii_case(&ch.login))
            {
                continue;
            }
            if let Some(rt) = rt_map.get(&ch.channel_id) {
                if !rt.is_live {
                    continue;
                }
                let Some(ref bid) = rt.broadcast_id else {
                    continue;
                };
                let matches_allowed = if !allowed_ids.is_empty() || !allowed_logins.is_empty() {
                    allowed_ids.iter().any(|id| id == &ch.channel_id)
                        || allowed_logins
                            .iter()
                            .any(|l| l.eq_ignore_ascii_case(&ch.login))
                } else if let Some(gid) = game_id {
                    rt.game_id.as_deref() == Some(gid)
                } else {
                    rt.active_drop_campaign_id.as_deref() == Some(campaign_id)
                };
                if matches_allowed {
                    found = Some(crate::twitch::gql::DropsLiveCandidate {
                        channel_id: ch.channel_id.clone(),
                        login: ch.login.clone(),
                        display_name: ch.display_name.clone(),
                        broadcast_id: bid.clone(),
                        game_id: rt.game_id.clone(),
                        game_name: rt.game_name.clone(),
                        title: rt.title.clone(),
                        viewer_count: rt.viewer_count.unwrap_or(0),
                        has_drops_tag: rt.has_drops_tag,
                    });
                    break;
                }
            }
        }
        found
    };

    // 2. Otherwise query Twitch GraphQL for a live eligible channel (allow.channels or category DROPS_ENABLED)
    let chosen = if let Some(local) = local_match {
        Some(local)
    } else {
        match state
            .gql
            .fetch_live_channels_for_drops_campaign(
                session,
                allowed_logins,
                allowed_ids,
                game_id,
                game_name,
                &exclude_list,
            )
            .await
        {
            Ok(list) => list.into_iter().next(),
            Err(err) => {
                tracing::warn!("Auto-Farm live lookup failed for {campaign_name}: {err}");
                None
            }
        }
    };

    // Ensure Auto-Farm wasn't cancelled while we awaited network I/O
    if state.auto_farm.read().await.campaign_id.as_deref() != Some(campaign_id) {
        return false;
    }

    let Some(cand) = chosen else {
        // No live stream available right now -> keep waiting_for_live = true and retry every 60s
        let was_waiting = state.auto_farm.read().await.waiting_for_live;
        let prev_temp_id = {
            let af = state.auto_farm.read().await;
            if af.is_temporary_channel {
                af.channel_id.clone()
            } else {
                None
            }
        };
        if let Some(tid) = prev_temp_id {
            state.channels_runtime.write().await.remove(&tid);
            state.hls_sessions.write().await.remove(&tid);
        }
        {
            let mut af = state.auto_farm.write().await;
            af.channel_id = None;
            af.channel_login = None;
            af.channel_display_name = None;
            af.is_temporary_channel = false;
            af.waiting_for_live = true;
        }
        if !was_waiting || offline_login.is_some() {
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Drops,
                channel_login: offline_login.map(String::from),
                message: i18n::log_auto_farm_waiting(lang, campaign_name, offline_login),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            if state.push_log(entry.clone()).await {
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
        }
        sync_all_sockets_and_slots(app).await;
        return false;
    };

    // Clean up previous temporary channel if switching to a different one
    let prev_temp_id = {
        let af = state.auto_farm.read().await;
        if af.is_temporary_channel && af.channel_id.as_deref() != Some(cand.channel_id.as_str()) {
            af.channel_id.clone()
        } else {
            None
        }
    };
    if let Some(tid) = prev_temp_id {
        state.channels_runtime.write().await.remove(&tid);
        state.hls_sessions.write().await.remove(&tid);
        state.spade_last_sent_at.write().await.remove(&tid);
    }

    let is_saved = state
        .config
        .read()
        .await
        .channels
        .iter()
        .any(|c| c.channel_id == cand.channel_id);

    // Insert or update runtime state for the chosen channel so HLS + Spade + IRC start immediately
    {
        let mut rt_map = state.channels_runtime.write().await;
        let rt = rt_map
            .entry(cand.channel_id.clone())
            .or_insert_with(|| ChannelRuntimeState {
                channel_id: cand.channel_id.clone(),
                login: cand.login.clone(),
                ..Default::default()
            });
        rt.login = cand.login.clone();
        rt.is_live = true;
        rt.broadcast_id = Some(cand.broadcast_id.clone());
        rt.game_id = cand.game_id.clone().or_else(|| game_id.map(String::from));
        rt.game_name = cand
            .game_name
            .clone()
            .or_else(|| game_name.map(String::from));
        rt.title = cand.title.clone();
        rt.viewer_count = Some(cand.viewer_count);
        rt.has_drops_tag = cand.has_drops_tag;
        rt.has_active_drops = true;
        rt.active_drop_campaign_id = Some(campaign_id.to_string());
        rt.active_drop_campaign_name = Some(campaign_name.to_string());
    }

    {
        let mut af = state.auto_farm.write().await;
        af.channel_id = Some(cand.channel_id.clone());
        af.channel_login = Some(cand.login.clone());
        af.channel_display_name = Some(cand.display_name.clone());
        af.is_temporary_channel = !is_saved;
        af.waiting_for_live = false;
    }

    let log_msg = if let Some(old_ch) = offline_login {
        i18n::log_auto_farm_switched(lang, old_ch, &cand.display_name, campaign_name)
    } else {
        i18n::log_auto_farm_started(lang, &cand.display_name, campaign_name)
    };
    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::Drops,
        channel_login: Some(cand.login.clone()),
        message: log_msg,
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
    };
    if state.push_log(entry.clone()).await {
        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    }

    sync_all_sockets_and_slots(app).await;

    // Immediately fire HLS + Spade for the chosen channel so Drop progress begins right away
    let app_clone = app.clone();
    let target_login = cand.login.clone();
    tokio::spawn(async move {
        send_immediate_spade_for_logins(&app_clone, vec![target_login]).await;
    });

    true
}

/// Rotates Campaign Auto-Farm to another live eligible channel whenever the current channel goes
/// offline (Hermes `StreamDown`, HLS 404, or periodic poll).
pub async fn rotate_auto_farm_channel(app: &RuntimeContext, offline_login: Option<String>) {
    let state = app.state();
    let _guard = state.auto_farm_rotate_guard.lock().await;

    let Some(session) = state.session.read().await.clone() else {
        return;
    };
    let af = state.auto_farm.read().await.clone();
    let Some(cid) = af.campaign_id else {
        return;
    };

    // Stop automatically if 100% of rewards in the campaign are already claimed
    if is_auto_farm_campaign_completed(&state).await {
        let _ = stop_campaign_auto_farm_internal(app, true).await;
        return;
    }

    let (camp_name, game_id, game_name, allowed_logins, allowed_ids) = {
        let campaigns = state.active_campaigns.read().await;
        let drops = state.drops.read().await;
        if let Some(c) = campaigns.iter().find(|c| c.id == cid) {
            (
                if c.name.trim().is_empty() {
                    af.campaign_name.clone().unwrap_or_else(|| cid.clone())
                } else {
                    c.name.clone()
                },
                c.game_id.clone(),
                c.game_name.clone(),
                c.allowed_channel_logins.clone(),
                c.allowed_channel_ids.clone(),
            )
        } else if let Some(d) = drops.iter().find(|d| d.campaign_id == cid) {
            (
                if d.campaign_name.trim().is_empty() {
                    af.campaign_name.clone().unwrap_or_else(|| cid.clone())
                } else {
                    d.campaign_name.clone()
                },
                d.game_id.clone(),
                d.game_name.clone(),
                d.allowed_channel_logins.clone(),
                d.allowed_channel_ids.clone(),
            )
        } else {
            (
                af.campaign_name.clone().unwrap_or_else(|| cid.clone()),
                None,
                af.game_name.clone(),
                Vec::new(),
                Vec::new(),
            )
        }
    };

    let _ = select_and_activate_auto_farm_channel(
        app,
        &session,
        &cid,
        &camp_name,
        game_id.as_deref(),
        game_name.as_deref(),
        &allowed_logins,
        &allowed_ids,
        offline_login.as_deref(),
    )
    .await;
}

/// Periodic 60-second health check for Campaign Auto-Farm:
/// - Auto-stops if 100% of the campaign's Drops have been claimed.
/// - Retries finding a live channel when `waiting_for_live == true` or if the farmed channel went offline.
async fn check_auto_farm_health(app: &RuntimeContext) {
    let state = app.state();
    if state.paused.load(Ordering::Relaxed) {
        return;
    }
    let af = state.auto_farm.read().await.clone();
    if af.campaign_id.is_none() {
        return;
    }

    if is_auto_farm_campaign_completed(&state).await {
        let _ = stop_campaign_auto_farm_internal(app, true).await;
        return;
    }

    let needs_rotation = if af.waiting_for_live {
        true
    } else if let Some(ref ch_id) = af.channel_id {
        let rt_map = state.channels_runtime.read().await;
        !rt_map
            .get(ch_id)
            .map(|r| r.is_live && r.broadcast_id.is_some())
            .unwrap_or(false)
    } else {
        true
    };

    if needs_rotation {
        let offline = if af.waiting_for_live {
            None
        } else {
            af.channel_login.clone()
        };
        rotate_auto_farm_channel(app, offline).await;
    }
}
