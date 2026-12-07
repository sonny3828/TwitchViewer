use std::collections::{HashMap, HashSet};
use std::time::Duration;

use chrono::Utc;
use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use serde_json::{json, Value};
use tokio::sync::mpsc;
use tokio::time::{sleep, Instant};
use tokio_tungstenite::{connect_async, tungstenite::Message};

use crate::storage::secrets::StoredSession;
use crate::twitch::constants::HERMES_WS_URL;

#[derive(Debug, Clone)]
pub enum RealtimeCommand {
    /// Synchronize the sets of channel IDs to monitor:
    /// - `enabled_channels`: subscribed to `video-playback-by-id.<id>` for real-time stream-up/down.
    /// - `live_channels`: enabled live channels subscribed to `raid.<id>` and
    ///   `community-moments-channel-v1.<id>` (unsubscribed automatically when offline/disabled/paused).
    SyncChannels {
        enabled_channels: HashSet<String>,
        live_channels: HashSet<String>,
    },
    /// Update active OAuth session (triggers clean reconnect if user changed).
    UpdateSession(Option<StoredSession>),
    /// Gracefully shut down the Hermes worker task.
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum RealtimeEvent {
    Connected,
    Disconnected(String),
    StreamUp {
        channel_id: String,
    },
    StreamDown {
        channel_id: String,
    },
    ViewerCount {
        channel_id: String,
        viewers: u64,
    },
    PointsEarned {
        channel_id: String,
        new_balance: u64,
        delta: i64,
        reason_code: String,
    },
    BonusChestAvailable {
        channel_id: String,
        claim_id: String,
    },
    DropProgress {
        drop_id: String,
        current_minutes: u32,
        required_minutes: u32,
    },
    DropClaimReady {
        drop_id: String,
        drop_instance_id: String,
    },
    RaidUpdate {
        channel_id: String,
        raid_id: String,
        target_login: String,
    },
    MomentAvailable {
        channel_id: String,
        moment_id: String,
    },
}

/// Spawns the background Twitch Hermes WebSocket task.
/// Maintains a single lightweight TLS WebSocket for all real-time Twitch events.
pub fn spawn_hermes_client(
    mut cmd_rx: mpsc::Receiver<RealtimeCommand>,
    event_tx: mpsc::Sender<RealtimeEvent>,
) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let mut session: Option<StoredSession> = None;
        let mut desired_enabled: HashSet<String> = HashSet::new();
        let mut desired_live: HashSet<String> = HashSet::new();
        let mut reconnect_url: Option<String> = None;
        let mut backoff_attempt: u32 = 0;

        loop {
            // Wait until we have a valid authenticated session
            while session.is_none() {
                match cmd_rx.recv().await {
                    Some(RealtimeCommand::UpdateSession(s)) => session = s,
                    Some(RealtimeCommand::SyncChannels {
                        enabled_channels,
                        live_channels,
                    }) => {
                        desired_enabled = enabled_channels;
                        desired_live = live_channels;
                    }
                    Some(RealtimeCommand::Shutdown) | None => return,
                }
            }

            let active_session = session.clone().unwrap();
            let ws_url = reconnect_url.take().unwrap_or_else(|| {
                format!("{HERMES_WS_URL}?clientId={}", active_session.client_id)
            });

            match connect_async(&ws_url).await {
                Ok((ws_stream, _)) => {
                    backoff_attempt = 0;
                    tracing::info!("Connected to Twitch Hermes WebSocket");
                    let _ = event_tx.send(RealtimeEvent::Connected).await;

                    let (mut write, mut read) = ws_stream.split();
                    let mut subscribed_topics: HashMap<String, String> = HashMap::new(); // topic -> sub_id
                    // Strict 45s keepalive silence watchdog: reconnect immediately if server stops sending frames
                    let mut keepalive_timeout = Duration::from_secs(45);
                    let mut last_server_msg = Instant::now();
                    let mut welcomed = false;
                    let mut check_tick = tokio::time::interval(Duration::from_secs(5));
                    let mut disconnect_reason = "Hermes disconnected".to_string();

                    loop {
                        tokio::select! {
                            _ = check_tick.tick() => {
                                if last_server_msg.elapsed() >= keepalive_timeout {
                                    tracing::warn!(
                                        "Hermes keepalive silence timeout ({}s) exceeded; closing and reconnecting.",
                                        keepalive_timeout.as_secs()
                                    );
                                    disconnect_reason = format!(
                                        "keepalive timeout ({}s)",
                                        keepalive_timeout.as_secs()
                                    );
                                    let _ = write.close().await;
                                    break;
                                }
                            }
                            cmd = cmd_rx.recv() => {
                                match cmd {
                                    Some(RealtimeCommand::SyncChannels {
                                        enabled_channels,
                                        live_channels,
                                    }) => {
                                        desired_enabled = enabled_channels;
                                        desired_live = live_channels;
                                        if welcomed {
                                            if sync_hermes_topics(
                                                &mut write,
                                                &active_session,
                                                &desired_enabled,
                                                &desired_live,
                                                &mut subscribed_topics,
                                            ).await.is_err() {
                                                break;
                                            }
                                        }
                                    }
                                    Some(RealtimeCommand::UpdateSession(new_sess)) => {
                                        let changed = match &new_sess {
                                            Some(s) => s.access_token != active_session.access_token || s.user_id != active_session.user_id,
                                            None => true,
                                        };
                                        session = new_sess;
                                        if changed {
                                            let _ = write.close().await;
                                            break;
                                        }
                                    }
                                    Some(RealtimeCommand::Shutdown) | None => {
                                        let _ = write.close().await;
                                        return;
                                    }
                                }
                            }
                            frame = read.next() => {
                                match frame {
                                    Some(Ok(Message::Text(text))) => {
                                        last_server_msg = Instant::now();
                                        let Ok(val) = serde_json::from_str::<Value>(&text) else {
                                            continue;
                                        };
                                        let msg_type = val.get("type").and_then(Value::as_str).unwrap_or("");
                                        match msg_type {
                                            "welcome" => {
                                                welcomed = true;
                                                if let Some(sec) = val.pointer("/welcome/keepaliveSec").and_then(Value::as_u64) {
                                                    keepalive_timeout = Duration::from_secs(sec.clamp(15, 45));
                                                }
                                                // Authenticate session on Hermes v1 before subscribing to user topics
                                                let auth_frame = json!({
                                                    "id": uuid::Uuid::new_v4().to_string(),
                                                    "type": "authenticate",
                                                    "timestamp": Utc::now().to_rfc3339(),
                                                    "authenticate": {
                                                        "token": active_session.access_token
                                                    }
                                                });
                                                if write.send(Message::Text(auth_frame.to_string().into())).await.is_err() {
                                                    break;
                                                }
                                                if sync_hermes_topics(
                                                    &mut write,
                                                    &active_session,
                                                    &desired_enabled,
                                                    &desired_live,
                                                    &mut subscribed_topics,
                                                ).await.is_err() {
                                                    break;
                                                }
                                            }
                                            "keepalive" => {}
                                            "reconnect" => {
                                                reconnect_url = val
                                                    .pointer("/reconnect/url")
                                                    .and_then(Value::as_str)
                                                    .map(String::from);
                                                tracing::info!("Hermes requested graceful reconnect.");
                                                break;
                                            }
                                            "notification" => {
                                                if let Some(events) = parse_hermes_notification(&val) {
                                                    for ev in events {
                                                        let _ = event_tx.send(ev).await;
                                                    }
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                    Some(Ok(Message::Ping(payload))) => {
                                        last_server_msg = Instant::now();
                                        if write.send(Message::Pong(payload)).await.is_err() {
                                            break;
                                        }
                                    }
                                    Some(Ok(Message::Pong(_))) => {
                                        last_server_msg = Instant::now();
                                    }
                                    Some(Ok(Message::Close(_))) | None => {
                                        tracing::warn!("Hermes WebSocket closed by server.");
                                        disconnect_reason = "closed by server".to_string();
                                        break;
                                    }
                                    Some(Err(err)) => {
                                        tracing::warn!("Hermes WebSocket read error: {err}");
                                        disconnect_reason = err.to_string();
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }

                    let _ = event_tx
                        .send(RealtimeEvent::Disconnected(disconnect_reason))
                        .await;
                }
                Err(err) => {
                    tracing::warn!("Hermes connection failed: {err}");
                    let _ = event_tx
                        .send(RealtimeEvent::Disconnected(err.to_string()))
                        .await;
                }
            }

            if session.is_none() {
                continue;
            }

            let delay_ms = if reconnect_url.is_some() {
                250
            } else {
                let base = 1500u64.saturating_mul(1u64 << backoff_attempt.min(5));
                backoff_attempt = backoff_attempt.saturating_add(1);
                let jitter: u64 = rand::thread_rng().gen_range(0..=800);
                (base + jitter).min(45_000)
            };

            // Sleep with cancellation awareness so Shutdown / UpdateSession is immediate
            tokio::select! {
                _ = sleep(Duration::from_millis(delay_ms)) => {}
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(RealtimeCommand::UpdateSession(s)) => session = s,
                        Some(RealtimeCommand::SyncChannels {
                            enabled_channels,
                            live_channels,
                        }) => {
                            desired_enabled = enabled_channels;
                            desired_live = live_channels;
                        }
                        Some(RealtimeCommand::Shutdown) | None => return,
                    }
                }
            }
        }
    })
}

fn desired_topics_for(
    session: &StoredSession,
    enabled_channels: &HashSet<String>,
    live_channels: &HashSet<String>,
) -> HashSet<String> {
    let mut topics = HashSet::with_capacity(2 + enabled_channels.len() + live_channels.len() * 2);
    topics.insert(format!("community-points-user-v1.{}", session.user_id));
    topics.insert(format!("user-drop-events.{}", session.user_id));
    for ch_id in enabled_channels {
        topics.insert(format!("video-playback-by-id.{ch_id}"));
    }
    for ch_id in live_channels {
        topics.insert(format!("raid.{ch_id}"));
        topics.insert(format!("community-moments-channel-v1.{ch_id}"));
    }
    topics
}

async fn sync_hermes_topics<S>(
    write: &mut S,
    session: &StoredSession,
    desired_enabled: &HashSet<String>,
    desired_live: &HashSet<String>,
    subscribed: &mut HashMap<String, String>,
) -> Result<(), ()>
where
    S: SinkExt<Message> + Unpin,
{
    let desired = desired_topics_for(session, desired_enabled, desired_live);

    // Unsubscribe removed topics
    let to_remove: Vec<(String, String)> = subscribed
        .iter()
        .filter(|(topic, _)| !desired.contains(*topic))
        .map(|(t, id)| (t.clone(), id.clone()))
        .collect();

    for (topic, sub_id) in to_remove {
        let frame = json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "type": "unsubscribe",
            "timestamp": Utc::now().to_rfc3339(),
            "unsubscribe": {
                "id": sub_id
            }
        });
        write.send(Message::Text(frame.to_string().into())).await.map_err(|_| ())?;
        subscribed.remove(&topic);
    }

    // Subscribe missing topics
    for topic in desired {
        if subscribed.contains_key(&topic) {
            continue;
        }
        let sub_id = uuid::Uuid::new_v4().to_string();
        let frame = json!({
            "id": uuid::Uuid::new_v4().to_string(),
            "type": "subscribe",
            "timestamp": Utc::now().to_rfc3339(),
            "subscribe": {
                "id": sub_id,
                "type": "pubsub",
                "pubsub": {
                    "topic": topic
                }
            },
            "auth": session.access_token
        });
        write.send(Message::Text(frame.to_string().into())).await.map_err(|_| ())?;
        subscribed.insert(topic, sub_id);
    }

    Ok(())
}

/// Parses a Hermes `notification` frame into typed domain events.
pub fn parse_hermes_notification(frame: &Value) -> Option<Vec<RealtimeEvent>> {
    let pubsub_raw = frame
        .pointer("/notification/pubsub")
        .and_then(Value::as_str)?;
    let inner: Value = serde_json::from_str(pubsub_raw).ok()?;
    let ev_type = inner.get("type").and_then(Value::as_str).unwrap_or("");
    let mut out = Vec::new();

    match ev_type {
        "points-earned" => {
            let channel_id = inner.pointer("/data/channel_id").and_then(Value::as_str)?;
            let new_balance = inner
                .pointer("/data/balance/balance")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let delta = inner
                .pointer("/data/point_gain/total_points")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let reason_code = inner
                .pointer("/data/point_gain/reason_code")
                .and_then(Value::as_str)
                .unwrap_or("WATCH")
                .to_string();
            out.push(RealtimeEvent::PointsEarned {
                channel_id: channel_id.to_string(),
                new_balance,
                delta,
                reason_code,
            });
        }
        "claim-available" => {
            let claim = inner.pointer("/data/claim")?;
            let channel_id = claim.get("channel_id").and_then(Value::as_str)?;
            let claim_id = claim.get("id").and_then(Value::as_str)?;
            out.push(RealtimeEvent::BonusChestAvailable {
                channel_id: channel_id.to_string(),
                claim_id: claim_id.to_string(),
            });
        }
        "drop-progress" => {
            let drop_id = inner.pointer("/data/drop_id").and_then(Value::as_str)?;
            let current_minutes = value_as_u32(inner.pointer("/data/current_progress_min"))
                .unwrap_or(0);
            let required_minutes = value_as_u32(inner.pointer("/data/required_progress_min"))
                .unwrap_or(0);
            out.push(RealtimeEvent::DropProgress {
                drop_id: drop_id.to_string(),
                current_minutes,
                required_minutes,
            });
        }
        "drop-claim" => {
            let drop_id = inner.pointer("/data/drop_id").and_then(Value::as_str)?;
            let drop_instance_id = inner
                .pointer("/data/drop_instance_id")
                .and_then(Value::as_str)?;
            out.push(RealtimeEvent::DropClaimReady {
                drop_id: drop_id.to_string(),
                drop_instance_id: drop_instance_id.to_string(),
            });
        }
        "stream-up" => {
            if let Some(ch_id) = extract_channel_id_from_topic(frame) {
                out.push(RealtimeEvent::StreamUp { channel_id: ch_id });
            }
        }
        "stream-down" => {
            if let Some(ch_id) = extract_channel_id_from_topic(frame) {
                out.push(RealtimeEvent::StreamDown { channel_id: ch_id });
            }
        }
        "viewcount" => {
            if let Some(ch_id) = extract_channel_id_from_topic(frame) {
                if let Some(viewers) = inner.get("viewers").and_then(Value::as_u64) {
                    out.push(RealtimeEvent::ViewerCount {
                        channel_id: ch_id,
                        viewers,
                    });
                }
            }
        }
        "raid_update_v2" => {
            if let Some(raid) = inner.get("raid") {
                let channel_id = raid
                    .get("source_id")
                    .and_then(|v| {
                        v.as_str()
                            .map(String::from)
                            .or_else(|| v.as_u64().map(|n| n.to_string()))
                    })
                    .or_else(|| extract_channel_id_from_topic(frame));
                let raid_id = raid.get("id").and_then(Value::as_str);
                let target_login = raid
                    .get("target_login")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        raid.get("target_display_name")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                    })
                    .or_else(|| raid.get("target_id").and_then(Value::as_str))
                    .unwrap_or_default();
                if let (Some(channel_id), Some(raid_id)) = (channel_id, raid_id) {
                    if !raid_id.is_empty() {
                        out.push(RealtimeEvent::RaidUpdate {
                            channel_id,
                            raid_id: raid_id.to_string(),
                            target_login: target_login.to_string(),
                        });
                    }
                }
            }
        }
        "active" => {
            // community-moments-channel-v1 active moment event
            if let Some(moment_id) = inner.pointer("/data/moment_id").and_then(Value::as_str) {
                let channel_id = inner
                    .pointer("/data/channel_id")
                    .and_then(Value::as_str)
                    .map(String::from)
                    .or_else(|| extract_channel_id_from_topic(frame));
                if let Some(channel_id) = channel_id {
                    out.push(RealtimeEvent::MomentAvailable {
                        channel_id,
                        moment_id: moment_id.to_string(),
                    });
                }
            }
        }
        _ => {}
    }

    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn value_as_u32(v: Option<&Value>) -> Option<u32> {
    let val = v?;
    val.as_u64()
        .map(|n| n as u32)
        .or_else(|| val.as_str().and_then(|s| s.trim().parse::<u32>().ok()))
}

fn extract_channel_id_from_topic(frame: &Value) -> Option<String> {
    let topic = frame
        .pointer("/notification/subscription/pubsub/topic")
        .or_else(|| frame.pointer("/notification/topic"))
        .and_then(Value::as_str)?;
    topic.rsplit('.').next().map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hermes_bonus_chest_and_points() {
        let frame = json!({
            "type": "notification",
            "notification": {
                "pubsub": serde_json::to_string(&json!({
                    "type": "claim-available",
                    "data": {
                        "claim": {
                            "id": "claim-42",
                            "channel_id": "999"
                        }
                    }
                })).unwrap()
            }
        });
        let events = parse_hermes_notification(&frame).unwrap();
        assert_eq!(events.len(), 1);
        match &events[0] {
            RealtimeEvent::BonusChestAvailable {
                channel_id,
                claim_id,
            } => {
                assert_eq!(channel_id, "999");
                assert_eq!(claim_id, "claim-42");
            }
            _ => panic!("Expected BonusChestAvailable"),
        }
    }

    #[test]
    fn parses_hermes_drop_progress() {
        let frame = json!({
            "type": "notification",
            "notification": {
                "pubsub": serde_json::to_string(&json!({
                    "type": "drop-progress",
                    "data": {
                        "drop_id": "drop-1",
                        "current_progress_min": 45,
                        "required_progress_min": 60
                    }
                })).unwrap()
            }
        });
        let events = parse_hermes_notification(&frame).unwrap();
        match &events[0] {
            RealtimeEvent::DropProgress {
                drop_id,
                current_minutes,
                required_minutes,
            } => {
                assert_eq!(drop_id, "drop-1");
                assert_eq!(*current_minutes, 45);
                assert_eq!(*required_minutes, 60);
            }
            _ => panic!("Expected DropProgress"),
        }
    }

    #[test]
    fn parses_hermes_raid_update_v2() {
        let frame = json!({
            "type": "notification",
            "notification": {
                "pubsub": serde_json::to_string(&json!({
                    "type": "raid_update_v2",
                    "raid": {
                        "id": "raid-uuid-123",
                        "source_id": "111",
                        "target_login": "targetstreamer",
                        "viewer_count": 250
                    }
                })).unwrap()
            }
        });
        let events = parse_hermes_notification(&frame).unwrap();
        assert_eq!(events.len(), 1);
        match &events[0] {
            RealtimeEvent::RaidUpdate {
                channel_id,
                raid_id,
                target_login,
            } => {
                assert_eq!(channel_id, "111");
                assert_eq!(raid_id, "raid-uuid-123");
                assert_eq!(target_login, "targetstreamer");
            }
            _ => panic!("Expected RaidUpdate"),
        }
    }

    #[test]
    fn desired_topics_subscribes_raid_only_for_live_channels_and_unsubscribes_offline() {
        let session = StoredSession {
            access_token: "tok".to_string(),
            refresh_token: None,
            client_id: "cid".to_string(),
            user_id: "user42".to_string(),
            login: "me".to_string(),
            scopes: vec![],
            expires_at: None,
            source: "test".to_string(),
        };
        let enabled: HashSet<String> = ["100", "200"].into_iter().map(String::from).collect();
        let live: HashSet<String> = ["100"].into_iter().map(String::from).collect();

        let topics = desired_topics_for(&session, &enabled, &live);
        assert!(topics.contains("video-playback-by-id.100"));
        assert!(topics.contains("video-playback-by-id.200"));
        assert!(topics.contains("raid.100"));
        assert!(!topics.contains("raid.200"));
        assert!(topics.contains("community-moments-channel-v1.100"));
        assert!(!topics.contains("community-moments-channel-v1.200"));

        // When channel 100 goes offline, raid.100 is dropped from desired topics
        let live_after_offline: HashSet<String> = HashSet::new();
        let topics_after = desired_topics_for(&session, &enabled, &live_after_offline);
        assert!(!topics_after.contains("raid.100"));
        assert!(topics_after.contains("video-playback-by-id.100"));
    }
}
