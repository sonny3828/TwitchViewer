pub mod anon_irc;
pub mod parser;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use tauri::{AppHandle, Manager};
use tokio::sync::{mpsc, Mutex};

use crate::discord_webhook::{DiscordDispatchEvent, DiscordEventSource};
use crate::engine::giveaway::GiveawayDetector;
use crate::i18n;
use crate::models::config::{RadarCategoryConfig, RadarConfig, WebhookEventType};
use crate::models::events::{
    LogAddedPayload, RadarAlertPayload, EVENT_LOG_ADDED, EVENT_RADAR_ALERT, EVENT_RADAR_UPDATED,
    EVENT_STATE_CHANGED,
};
use crate::models::state::{
    AppState, LogCategory, LogEntry, RadarAlert, RadarCategoryRuntime, RadarChannelLiveInfo,
};
use crate::radar::anon_irc::{spawn_anon_irc_pool, AnonIrcPoolCommand, AnonIrcPoolEvent};
use crate::system::notifications::send_clickable_url_toast;
use crate::system::tray::emit_if_window_open;
use crate::twitch::gql::{RadarCategoryStream, RadarLiveBatchItem};

/// List live-status scan cadence (2 min 30s).
const RADAR_LIST_SCAN_SECS: u64 = 150;
/// Category live-streams scan cadence (4 min).
const RADAR_CATEGORY_SCAN_SECS: u64 = 240;

#[derive(Default)]
struct RadarScanCache {
    list_live: HashMap<String, RadarLiveBatchItem>,
    category_streams: HashMap<String, Vec<RadarCategoryStream>>,
    last_list_scan: Option<Instant>,
    last_category_scan: Option<Instant>,
}

/// Spawns the 100% pure-Rust background Giveaways Radar engine.
/// Operates independently of WebView2 (remains fully active in System Tray)
/// and independently of main-account watching/login (uses anonymous `justinfan` IRC + public GQL).
pub fn spawn_radar_engine(app: AppHandle) {
    let (pool_cmd_tx, pool_cmd_rx) = mpsc::channel::<AnonIrcPoolCommand>(64);
    let (pool_ev_tx, mut pool_ev_rx) = mpsc::channel::<AnonIrcPoolEvent>(2048);

    spawn_anon_irc_pool(pool_cmd_rx, pool_ev_tx);

    let detector = Arc::new(Mutex::new(GiveawayDetector::new()));

    // Task 1: Incoming anonymous IRC events & Giveaway v2 detection
    let app_ev = app.clone();
    let detector_ev = detector.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ev) = pool_ev_rx.recv().await {
            handle_anon_irc_event(&app_ev, &detector_ev, ev).await;
        }
    });

    // Task 2: Periodic scanners (personal lists + Twitch categories) & pool reconciliation
    let app_loop = app.clone();
    let detector_prune = detector.clone();
    let pool_tx_loop = pool_cmd_tx.clone();
    tauri::async_runtime::spawn(async move {
        let mut cache = RadarScanCache::default();
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        let mut prune_tick = tokio::time::interval(Duration::from_secs(60));
        let mut was_enabled = false;

        // Small startup delay to let main app initialize cleanly
        tokio::time::sleep(Duration::from_secs(3)).await;

        let notify = {
            let state = app_loop.state::<AppState>();
            state.radar_notify.clone()
        };

        // Initial pass if Radar starts enabled
        run_radar_cycle(&app_loop, &pool_tx_loop, &mut cache, true, &mut was_enabled).await;

        loop {
            tokio::select! {
                _ = tick.tick() => {
                    run_radar_cycle(&app_loop, &pool_tx_loop, &mut cache, false, &mut was_enabled).await;
                }
                _ = notify.notified() => {
                    run_radar_cycle(&app_loop, &pool_tx_loop, &mut cache, true, &mut was_enabled).await;
                }
                _ = prune_tick.tick() => {
                    let (w1, w2) = {
                        let state = app_loop.state::<AppState>();
                        let g = &state.config.read().await.giveaways;
                        (g.window_seconds, g.plain_window_seconds)
                    };
                    detector_prune.lock().await.prune_stale(w1.max(w2), Instant::now());
                }
            }
        }
    });
}

async fn run_radar_cycle(
    app: &AppHandle,
    pool_tx: &mpsc::Sender<AnonIrcPoolCommand>,
    cache: &mut RadarScanCache,
    force_scan: bool,
    was_enabled: &mut bool,
) {
    let state = app.state::<AppState>();
    let radar_cfg = state.config.read().await.radar.clone();

    if !radar_cfg.enabled {
        if *was_enabled {
            *was_enabled = false;
            let _ = pool_tx
                .send(AnonIrcPoolCommand::SyncChannels(HashSet::new()))
                .await;
            {
                let mut live_map = state.radar_live_channels.write().await;
                for info in live_map.values_mut() {
                    info.joined_irc = false;
                }
            }
            emit_if_window_open(app, EVENT_RADAR_UPDATED, ());
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        return;
    }

    let just_enabled = !*was_enabled;
    *was_enabled = true;

    let now = Instant::now();

    // 1. Source A: Batch live-status check for enabled personal list channels (every 2m30s or forced)
    let enabled_list_logins: Vec<String> = radar_cfg
        .channels
        .iter()
        .filter(|c| c.enabled)
        .map(|c| c.login.to_lowercase())
        .collect();

    let need_list_scan = !enabled_list_logins.is_empty()
        && (force_scan
            || just_enabled
            || cache
                .last_list_scan
                .map(|t| now.duration_since(t) >= Duration::from_secs(RADAR_LIST_SCAN_SECS))
                .unwrap_or(true));

    if enabled_list_logins.is_empty() {
        cache.list_live.clear();
    } else if need_list_scan {
        match state
            .gql
            .fetch_radar_channels_live_batch(&enabled_list_logins)
            .await
        {
            Ok(items) => {
                cache.list_live.clear();
                for item in items {
                    if item.is_live {
                        cache.list_live.insert(item.login.clone(), item);
                    }
                }
                cache.last_list_scan = Some(Instant::now());
                *state.radar_last_list_scan_at.write().await = Some(Utc::now());
            }
            Err(err) => {
                tracing::warn!("Radar list GQL batch scan failed: {err}");
            }
        }
    }

    // 2. Source B: Category live-stream scans (every 4 min or forced)
    let enabled_categories: Vec<RadarCategoryConfig> = radar_cfg
        .categories
        .iter()
        .filter(|c| c.enabled)
        .cloned()
        .collect();

    let need_cat_scan = !enabled_categories.is_empty()
        && (force_scan
            || just_enabled
            || cache
                .last_category_scan
                .map(|t| now.duration_since(t) >= Duration::from_secs(RADAR_CATEGORY_SCAN_SECS))
                .unwrap_or(true));

    if enabled_categories.is_empty() {
        cache.category_streams.clear();
        state.radar_category_runtime.write().await.clear();
    } else if need_cat_scan {
        let mut new_cat_streams: HashMap<String, Vec<RadarCategoryStream>> = HashMap::new();
        let mut new_cat_runtime: HashMap<String, RadarCategoryRuntime> = HashMap::new();
        let scan_ts = Utc::now();

        for cat in &enabled_categories {
            // Fetch up to 4 pages (200 streams) if filters (language/title/max_viewers) are set,
            // or fewer pages if no restrictive filter and small max_channels.
            let has_filters = !cat.languages.is_empty()
                || !cat.title_keywords.is_empty()
                || cat.max_viewers > 0;
            let pages = if has_filters {
                4
            } else {
                ((cat.max_channels.clamp(1, 150) + 49) / 50).clamp(1, 4)
            };

            match state
                .gql
                .fetch_category_live_streams(&cat.name, cat.min_viewers, pages)
                .await
            {
                Ok(raw_streams) => {
                    let filtered = filter_category_streams(raw_streams, cat);
                    let matched_count = filtered.len();
                    new_cat_streams.insert(cat.id.clone(), filtered);
                    new_cat_runtime.insert(
                        cat.id.clone(),
                        RadarCategoryRuntime {
                            category_id: cat.id.clone(),
                            matched_live_count: matched_count,
                            joined_live_count: 0,
                            last_scanned_at: Some(scan_ts),
                            last_error: None,
                        },
                    );
                }
                Err(err) => {
                    tracing::warn!("Radar category scan failed for '{}': {err}", cat.name);
                    new_cat_runtime.insert(
                        cat.id.clone(),
                        RadarCategoryRuntime {
                            category_id: cat.id.clone(),
                            matched_live_count: 0,
                            joined_live_count: 0,
                            last_scanned_at: Some(scan_ts),
                            last_error: Some(err.to_string()),
                        },
                    );
                }
            }
        }

        cache.category_streams = new_cat_streams;
        cache.last_category_scan = Some(Instant::now());
        *state.radar_category_runtime.write().await = new_cat_runtime;
        *state.radar_last_category_scan_at.write().await = Some(scan_ts);
    }

    // 3. Merge & deduplicate live channels from Source A (priority) + Source B, capped at global limit
    reconcile_radar_targets(app, pool_tx, &radar_cfg, cache).await;
}

/// Applies language, viewer-range, title-keyword, and per-category limit filters.
pub fn filter_category_streams(
    streams: Vec<RadarCategoryStream>,
    cat: &RadarCategoryConfig,
) -> Vec<RadarCategoryStream> {
    let limit = cat.max_channels.clamp(1, 150);
    let langs: Vec<String> = cat
        .languages
        .iter()
        .map(|l| l.trim().to_uppercase())
        .filter(|l| !l.is_empty())
        .collect();
    let keywords: Vec<String> = cat
        .title_keywords
        .iter()
        .map(|k| k.trim().to_lowercase())
        .filter(|k| !k.is_empty())
        .collect();

    let mut out = Vec::with_capacity(limit.min(streams.len()));
    let mut seen: HashSet<String> = HashSet::new();

    for st in streams {
        if out.len() >= limit {
            break;
        }
        if !seen.insert(st.login.clone()) {
            continue;
        }
        if st.viewer_count < cat.min_viewers {
            continue;
        }
        if cat.max_viewers > 0 && st.viewer_count > cat.max_viewers {
            continue;
        }
        if !langs.is_empty() {
            let st_lang = st
                .language
                .as_deref()
                .map(|l| l.trim().to_uppercase())
                .unwrap_or_default();
            if !langs.iter().any(|l| l == &st_lang) {
                continue;
            }
        }
        if !keywords.is_empty() {
            let title_lower = st.title.to_lowercase();
            if !keywords.iter().any(|kw| title_lower.contains(kw)) {
                continue;
            }
        }
        out.push(st);
    }

    out
}

async fn reconcile_radar_targets(
    app: &AppHandle,
    pool_tx: &mpsc::Sender<AnonIrcPoolCommand>,
    radar_cfg: &RadarConfig,
    cache: &RadarScanCache,
) {
    let state = app.state::<AppState>();
    let global_cap = radar_cfg.max_online_channels.clamp(10, 300);

    // Preserve currently joined flags
    let prev_joined: HashSet<String> = state
        .radar_live_channels
        .read()
        .await
        .iter()
        .filter(|(_, info)| info.joined_irc)
        .map(|(k, _)| k.clone())
        .collect();

    let mut merged: HashMap<String, RadarChannelLiveInfo> = HashMap::new();
    let mut ordered_targets: Vec<String> = Vec::new();
    let mut target_set: HashSet<String> = HashSet::new();

    // Source A first: enabled personal list channels that are live
    for ch_cfg in radar_cfg.channels.iter().filter(|c| c.enabled) {
        let login = ch_cfg.login.to_lowercase();
        if let Some(live) = cache.list_live.get(&login) {
            if !live.is_live {
                continue;
            }
            let entry = merged
                .entry(login.clone())
                .or_insert_with(|| RadarChannelLiveInfo {
                    login: login.clone(),
                    display_name: live.display_name.clone(),
                    is_live: true,
                    title: live.title.clone(),
                    game_name: live.game_name.clone(),
                    viewer_count: live.viewer_count,
                    language: live.language.clone(),
                    joined_irc: prev_joined.contains(&login),
                    source_labels: Vec::new(),
                });
            if ch_cfg.tags.is_empty() {
                push_unique(&mut entry.source_labels, "List");
            } else {
                for tag in &ch_cfg.tags {
                    push_unique(&mut entry.source_labels, tag);
                }
            }
            if target_set.len() < global_cap && target_set.insert(login.clone()) {
                ordered_targets.push(login);
            }
        }
    }

    // Source B: enabled categories
    let mut cat_joined_counts: HashMap<String, usize> = HashMap::new();
    for cat in radar_cfg.categories.iter().filter(|c| c.enabled) {
        let Some(streams) = cache.category_streams.get(&cat.id) else {
            continue;
        };
        let mut count_for_cat = 0usize;
        for st in streams {
            let login = st.login.to_lowercase();
            let already_in_targets = target_set.contains(&login);
            if !already_in_targets && target_set.len() >= global_cap {
                continue;
            }
            if !already_in_targets {
                target_set.insert(login.clone());
                ordered_targets.push(login.clone());
            }
            count_for_cat += 1;

            let entry = merged
                .entry(login.clone())
                .or_insert_with(|| RadarChannelLiveInfo {
                    login: login.clone(),
                    display_name: st.display_name.clone(),
                    is_live: true,
                    title: Some(st.title.clone()),
                    game_name: Some(st.game_name.clone()),
                    viewer_count: Some(st.viewer_count),
                    language: st.language.clone(),
                    joined_irc: prev_joined.contains(&login),
                    source_labels: Vec::new(),
                });
            push_unique(&mut entry.source_labels, &cat.display_name);
        }
        cat_joined_counts.insert(cat.id.clone(), count_for_cat);
    }

    // Keep only channels selected within global_cap as live/active targets (and keep live metadata for list channels)
    for (login, info) in merged.iter_mut() {
        if !target_set.contains(login) {
            info.joined_irc = false;
        }
    }

    {
        let mut cat_rt = state.radar_category_runtime.write().await;
        for (cat_id, cnt) in cat_joined_counts {
            if let Some(rt) = cat_rt.get_mut(&cat_id) {
                rt.joined_live_count = cnt;
            }
        }
    }

    *state.radar_live_channels.write().await = merged;

    let _ = pool_tx
        .send(AnonIrcPoolCommand::SyncChannels(target_set))
        .await;

    emit_if_window_open(app, EVENT_RADAR_UPDATED, ());
    emit_if_window_open(app, EVENT_STATE_CHANGED, ());
}

async fn handle_anon_irc_event(
    app: &AppHandle,
    detector: &Arc<Mutex<GiveawayDetector>>,
    event: AnonIrcPoolEvent,
) {
    let state = app.state::<AppState>();

    match event {
        AnonIrcPoolEvent::SocketsChanged { active_sockets } => {
            state
                .radar_active_sockets
                .store(active_sockets, Ordering::Relaxed);
            emit_if_window_open(app, EVENT_RADAR_UPDATED, ());
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());
        }
        AnonIrcPoolEvent::Joined(ch) => {
            if let Some(info) = state.radar_live_channels.write().await.get_mut(&ch) {
                info.joined_irc = true;
            }
            emit_if_window_open(app, EVENT_RADAR_UPDATED, ());
        }
        AnonIrcPoolEvent::Parted(ch) => {
            if let Some(info) = state.radar_live_channels.write().await.get_mut(&ch) {
                info.joined_irc = false;
            }
            emit_if_window_open(app, EVENT_RADAR_UPDATED, ());
        }
        AnonIrcPoolEvent::PrivMsg {
            channel,
            user_id,
            username: _,
            text,
            emotes,
            is_privileged_announcer,
        } => {
            let (radar_enabled, radar_notifs, mut g_cfg) = {
                let cfg = state.config.read().await;
                (
                    cfg.radar.enabled,
                    cfg.radar.windows_notifications,
                    cfg.giveaways.clone(),
                )
            };
            if !radar_enabled {
                return;
            }
            // Radar has its own independent ON/OFF toggle; force detector enabled when Radar is active.
            g_cfg.enabled = true;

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

            let (source_label, source_tags, stream_title, game_name, viewer_count) = {
                let live_map = state.radar_live_channels.read().await;
                if let Some(info) = live_map.get(&trig.channel_login) {
                    let src = if info.source_labels.is_empty() {
                        "Radar".to_string()
                    } else {
                        info.source_labels.join(" · ")
                    };
                    (
                        src,
                        info.source_labels.clone(),
                        info.title.clone(),
                        info.game_name.clone(),
                        info.viewer_count,
                    )
                } else {
                    ("Radar".to_string(), Vec::new(), None, None, None)
                }
            };

            let now = Utc::now();
            let alert = RadarAlert {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: now,
                channel_login: trig.channel_login.clone(),
                command: trig.command.clone(),
                unique_users: trig.unique_users,
                confidence: trig.confidence,
                is_plain_word: trig.is_plain_word,
                source_label: source_label.clone(),
                stream_title: stream_title.clone(),
                viewer_count,
            };

            state.push_radar_alert(alert.clone()).await;
            state.record_stat(|s| s.giveaways_detected += 1).await;

            let lang = state.lang();
            let log_entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: now,
                category: LogCategory::Giveaways,
                channel_login: Some(trig.channel_login.clone()),
                message: i18n::log_radar_alert(
                    lang,
                    &trig.channel_login,
                    &trig.command,
                    trig.unique_users,
                    &source_label,
                    trig.confidence,
                ),
                giveaway_command: Some(trig.command.clone()),
                giveaway_auto_sent: Some(false),
                is_debug: false,
            };
            state.push_log(log_entry.clone()).await;

            emit_if_window_open(app, EVENT_RADAR_ALERT, RadarAlertPayload { alert });
            emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry: log_entry });
            emit_if_window_open(app, EVENT_STATE_CHANGED, ());

            let mut d_ev = DiscordDispatchEvent::new(
                WebhookEventType::GiveawayDetected,
                DiscordEventSource::Radar,
            );
            d_ev.channel_login = Some(trig.channel_login.clone());
            d_ev.source_tags = source_tags;
            d_ev.command = Some(trig.command.clone());
            d_ev.confidence = Some(trig.confidence);
            d_ev.unique_users = Some(trig.unique_users);
            d_ev.stream_title = stream_title.clone();
            d_ev.game_name = game_name;
            d_ev.viewer_count = viewer_count;
            state.dispatch_discord(d_ev);

            crate::push_notify::dispatch_push_notification(
                app,
                crate::push_notify::PushNotificationEvent::GiveawayDetected {
                    channel: trig.channel_login.clone(),
                    command: trig.command.clone(),
                    unique_users: trig.unique_users,
                },
            );

            if radar_notifs {
                let url = format!("https://twitch.tv/{}", trig.channel_login);
                let title = i18n::toast_radar_title(lang, &trig.channel_login, &trig.command);
                let body = i18n::toast_radar_body(
                    lang,
                    trig.unique_users,
                    &source_label,
                    trig.confidence,
                );
                let _ = send_clickable_url_toast(
                    &title,
                    &body,
                    Some(&url),
                    Some(i18n::toast_open_channel(lang)),
                );
            }
        }
    }
}

fn push_unique(list: &mut Vec<String>, item: &str) {
    if !list.iter().any(|existing| existing.eq_ignore_ascii_case(item)) {
        list.push(item.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_category_streams_by_language_viewers_keywords_and_limit() {
        let cat = RadarCategoryConfig {
            id: "c1".to_string(),
            game_id: Some("490377".to_string()),
            name: "Sea of Thieves".to_string(),
            display_name: "Sea of Thieves".to_string(),
            enabled: true,
            languages: vec!["FR".to_string(), "EN".to_string()],
            min_viewers: 10,
            max_viewers: 500,
            title_keywords: vec!["giveaway".to_string(), "6pack".to_string()],
            max_channels: 2,
        };

        let streams = vec![
            RadarCategoryStream {
                login: "too_big".into(),
                display_name: "TooBig".into(),
                title: "Big Giveaway".into(),
                viewer_count: 900,
                language: Some("EN".into()),
                game_name: "Sea of Thieves".into(),
            },
            RadarCategoryStream {
                login: "wrong_lang".into(),
                display_name: "WrongLang".into(),
                title: "Giveaway DE".into(),
                viewer_count: 50,
                language: Some("DE".into()),
                game_name: "Sea of Thieves".into(),
            },
            RadarCategoryStream {
                login: "no_kw".into(),
                display_name: "NoKw".into(),
                title: "Just sailing".into(),
                viewer_count: 50,
                language: Some("FR".into()),
                game_name: "Sea of Thieves".into(),
            },
            RadarCategoryStream {
                login: "match_1".into(),
                display_name: "Match1".into(),
                title: "FR 6Pack Obsidian!".into(),
                viewer_count: 80,
                language: Some("fr".into()),
                game_name: "Sea of Thieves".into(),
            },
            RadarCategoryStream {
                login: "match_2".into(),
                display_name: "Match2".into(),
                title: "Huge GIVEAWAY tonight".into(),
                viewer_count: 25,
                language: Some("EN".into()),
                game_name: "Sea of Thieves".into(),
            },
            RadarCategoryStream {
                login: "match_3_over_cap".into(),
                display_name: "Match3".into(),
                title: "Giveaway".into(),
                viewer_count: 15,
                language: Some("EN".into()),
                game_name: "Sea of Thieves".into(),
            },
        ];

        let filtered = filter_category_streams(streams, &cat);
        let logins: Vec<&str> = filtered.iter().map(|s| s.login.as_str()).collect();
        assert_eq!(logins, vec!["match_1", "match_2"]);
    }
}
