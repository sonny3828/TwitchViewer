use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use tokio::sync::mpsc;
use tokio::time::{sleep, Instant};
use tokio_tungstenite::{connect_async, tungstenite::Message};

use crate::twitch::constants::IRC_WS_URL;
use crate::twitch::irc::{parse_irc_line, IrcEvent, ParsedIrc};

/// Target maximum number of live channels per anonymous IRC WebSocket shard (~80-90).
pub const SHARD_CAPACITY: usize = 85;
/// Safe join rate strictly within Twitch's 15-18 JOINs / 10s budget per connection.
const MAX_JOINS_PER_WINDOW: usize = 16;
const JOIN_WINDOW_SECS: u64 = 10;

/// Strict read-only commands for the anonymous `justinfan` IRC pool.
/// By design, NO `SendPrivMsg` command exists on this pool.
#[derive(Debug, Clone)]
pub enum AnonIrcPoolCommand {
    /// Replace the full set of desired LIVE channel logins (lowercase) to monitor.
    SyncChannels(HashSet<String>),
    /// Gracefully close all anonymous shards.
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum AnonIrcPoolEvent {
    SocketsChanged {
        active_sockets: usize,
    },
    Joined(String),
    Parted(String),
    PrivMsg {
        channel: String,
        user_id: String,
        username: String,
        text: String,
        emotes: String,
        is_privileged_announcer: bool,
    },
}

enum ShardCmd {
    Sync(HashSet<String>),
    Shutdown,
}

enum ShardInternalEvent {
    Connected(usize),
    Disconnected(usize, Vec<String>),
    Joined(String),
    Parted(String),
    PrivMsg {
        channel: String,
        user_id: String,
        username: String,
        text: String,
        emotes: String,
        is_privileged_announcer: bool,
    },
}

struct ShardHandle {
    tx: mpsc::Sender<ShardCmd>,
    assigned: HashSet<String>,
    connected: bool,
}

/// Spawns the sharded anonymous read-only IRC pool (`justinfan<5_digits>`).
/// - Uses ZERO user OAuth credentials (`PASS SCHMOOPIIE`, `NICK justinfanXXXXX`).
/// - Requests `CAP REQ :twitch.tv/tags twitch.tv/commands` for IRCv3 `emotes=`, `badges=`, `mod=`.
/// - Distributes live channels across shards of ~85 channels each with sticky assignment.
/// - Throttles `JOIN` to max 16 per 10s per socket.
/// - Shuts down all sockets cleanly when desired channels is empty (0 RAM / 0 connections).
pub fn spawn_anon_irc_pool(
    mut cmd_rx: mpsc::Receiver<AnonIrcPoolCommand>,
    event_tx: mpsc::Sender<AnonIrcPoolEvent>,
) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let mut shards: HashMap<usize, ShardHandle> = HashMap::new();
        let mut next_shard_id: usize = 1;
        let (internal_tx, mut internal_rx) = mpsc::channel::<ShardInternalEvent>(2048);

        loop {
            tokio::select! {
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(AnonIrcPoolCommand::SyncChannels(raw_desired)) => {
                            let desired: HashSet<String> = raw_desired
                                .into_iter()
                                .map(|s| s.trim().to_lowercase())
                                .filter(|s| !s.is_empty())
                                .collect();

                            rebalance_shards(
                                &desired,
                                &mut shards,
                                &mut next_shard_id,
                                &internal_tx,
                            ).await;

                            let active = shards.values().filter(|s| s.connected).count();
                            let _ = event_tx.send(AnonIrcPoolEvent::SocketsChanged { active_sockets: active }).await;
                        }
                        Some(AnonIrcPoolCommand::Shutdown) | None => {
                            for (_, shard) in shards.drain() {
                                let _ = shard.tx.send(ShardCmd::Shutdown).await;
                            }
                            let _ = event_tx.send(AnonIrcPoolEvent::SocketsChanged { active_sockets: 0 }).await;
                            return;
                        }
                    }
                }
                ev = internal_rx.recv() => {
                    let Some(ev) = ev else { continue };
                    match ev {
                        ShardInternalEvent::Connected(id) => {
                            if let Some(s) = shards.get_mut(&id) {
                                s.connected = true;
                            }
                            let active = shards.values().filter(|s| s.connected).count();
                            let _ = event_tx.send(AnonIrcPoolEvent::SocketsChanged { active_sockets: active }).await;
                        }
                        ShardInternalEvent::Disconnected(id, lost_channels) => {
                            if let Some(s) = shards.get_mut(&id) {
                                s.connected = false;
                            }
                            for ch in lost_channels {
                                let _ = event_tx.send(AnonIrcPoolEvent::Parted(ch)).await;
                            }
                            let active = shards.values().filter(|s| s.connected).count();
                            let _ = event_tx.send(AnonIrcPoolEvent::SocketsChanged { active_sockets: active }).await;
                        }
                        ShardInternalEvent::Joined(ch) => {
                            let _ = event_tx.send(AnonIrcPoolEvent::Joined(ch)).await;
                        }
                        ShardInternalEvent::Parted(ch) => {
                            let _ = event_tx.send(AnonIrcPoolEvent::Parted(ch)).await;
                        }
                        ShardInternalEvent::PrivMsg {
                            channel,
                            user_id,
                            username,
                            text,
                            emotes,
                            is_privileged_announcer,
                        } => {
                            let _ = event_tx.send(AnonIrcPoolEvent::PrivMsg {
                                channel,
                                user_id,
                                username,
                                text,
                                emotes,
                                is_privileged_announcer,
                            }).await;
                        }
                    }
                }
            }
        }
    })
}

async fn rebalance_shards(
    desired: &HashSet<String>,
    shards: &mut HashMap<usize, ShardHandle>,
    next_shard_id: &mut usize,
    internal_tx: &mpsc::Sender<ShardInternalEvent>,
) {
    if desired.is_empty() {
        for (_, shard) in shards.drain() {
            let _ = shard.tx.send(ShardCmd::Shutdown).await;
        }
        return;
    }

    // 1. Remove channels that are no longer desired from existing shards (sticky retention)
    let mut already_assigned: HashSet<String> = HashSet::with_capacity(desired.len());
    for shard in shards.values_mut() {
        shard.assigned.retain(|ch| desired.contains(ch));
        for ch in &shard.assigned {
            already_assigned.insert(ch.clone());
        }
    }

    // 2. Collect newly added channels (sorted deterministically)
    let mut unassigned: Vec<String> = desired
        .difference(&already_assigned)
        .cloned()
        .collect();
    unassigned.sort();

    // 3. Fill existing shards up to SHARD_CAPACITY
    let mut existing_ids: Vec<usize> = shards.keys().copied().collect();
    existing_ids.sort();
    for id in existing_ids {
        if unassigned.is_empty() {
            break;
        }
        if let Some(shard) = shards.get_mut(&id) {
            while shard.assigned.len() < SHARD_CAPACITY {
                if let Some(ch) = unassigned.pop() {
                    shard.assigned.insert(ch);
                } else {
                    break;
                }
            }
        }
    }

    // 4. Spawn new shards for any remaining unassigned channels
    while !unassigned.is_empty() {
        let mut batch: HashSet<String> = HashSet::with_capacity(SHARD_CAPACITY);
        for _ in 0..SHARD_CAPACITY {
            if let Some(ch) = unassigned.pop() {
                batch.insert(ch);
            } else {
                break;
            }
        }
        let id = *next_shard_id;
        *next_shard_id += 1;
        let (tx, rx) = mpsc::channel::<ShardCmd>(16);
        spawn_anon_shard(id, rx, internal_tx.clone());
        shards.insert(
            id,
            ShardHandle {
                tx,
                assigned: batch,
                connected: false,
            },
        );
    }

    // 5. Shut down any shard that became completely empty
    let empty_ids: Vec<usize> = shards
        .iter()
        .filter(|(_, s)| s.assigned.is_empty())
        .map(|(id, _)| *id)
        .collect();
    for id in empty_ids {
        if let Some(shard) = shards.remove(&id) {
            let _ = shard.tx.send(ShardCmd::Shutdown).await;
        }
    }

    // 6. Push updated target sets to all active shards
    for shard in shards.values() {
        let _ = shard.tx.send(ShardCmd::Sync(shard.assigned.clone())).await;
    }
}

/// Pure helper computing shard bucket counts (tested independently).
pub fn compute_shard_count(channel_count: usize) -> usize {
    if channel_count == 0 {
        0
    } else {
        (channel_count + SHARD_CAPACITY - 1) / SHARD_CAPACITY
    }
}

fn generate_justinfan_nick() -> String {
    let digits: u32 = rand::thread_rng().gen_range(10000..=99999);
    format!("justinfan{digits}")
}

fn spawn_anon_shard(
    shard_id: usize,
    mut cmd_rx: mpsc::Receiver<ShardCmd>,
    event_tx: mpsc::Sender<ShardInternalEvent>,
) {
    tauri::async_runtime::spawn(async move {
        let mut desired_channels: HashSet<String> = HashSet::new();
        let mut backoff_attempt: u32 = 0;

        loop {
            while desired_channels.is_empty() {
                match cmd_rx.recv().await {
                    Some(ShardCmd::Sync(chs)) => desired_channels = chs,
                    Some(ShardCmd::Shutdown) | None => return,
                }
            }

            let nick = generate_justinfan_nick();
            match connect_async(IRC_WS_URL).await {
                Ok((ws_stream, _)) => {
                    backoff_attempt = 0;
                    tracing::info!("Radar anonymous IRC shard #{shard_id} connected as {nick}");
                    let (mut write, mut read) = ws_stream.split();

                    // Anonymous read-only handshake with IRCv3 tags & commands
                    let handshake = [
                        "CAP REQ :twitch.tv/tags twitch.tv/commands".to_string(),
                        "PASS SCHMOOPIIE".to_string(),
                        format!("NICK {nick}"),
                    ];
                    let mut handshake_ok = true;
                    for line in handshake {
                        if write
                            .send(Message::Text(format!("{line}\r\n").into()))
                            .await
                            .is_err()
                        {
                            handshake_ok = false;
                            break;
                        }
                    }
                    if !handshake_ok {
                        continue;
                    }

                    let _ = event_tx.send(ShardInternalEvent::Connected(shard_id)).await;

                    let mut joined_channels: HashSet<String> = HashSet::new();
                    let mut join_timestamps: VecDeque<Instant> = VecDeque::new();
                    let mut last_server_activity = Instant::now();
                    let mut pump_tick = tokio::time::interval(Duration::from_millis(450));
                    let mut ping_tick = tokio::time::interval(Duration::from_secs(120));

                    loop {
                        tokio::select! {
                            _ = ping_tick.tick() => {
                                if last_server_activity.elapsed() > Duration::from_secs(300) {
                                    tracing::warn!("Radar IRC shard #{shard_id} keepalive timeout; reconnecting.");
                                    break;
                                }
                                if write.send(Message::Text("PING :tmi.twitch.tv\r\n".into())).await.is_err() {
                                    break;
                                }
                            }
                            _ = pump_tick.tick() => {
                                if desired_channels.is_empty() {
                                    for ch in joined_channels.drain() {
                                        let _ = write.send(Message::Text(format!("PART #{ch}\r\n").into())).await;
                                        let _ = event_tx.send(ShardInternalEvent::Parted(ch)).await;
                                    }
                                    let _ = write.close().await;
                                    break;
                                }

                                // 1. PART channels that went offline or dropped out of filters
                                let to_part: Vec<String> = joined_channels
                                    .difference(&desired_channels)
                                    .cloned()
                                    .collect();
                                for ch in to_part {
                                    if write.send(Message::Text(format!("PART #{ch}\r\n").into())).await.is_err() {
                                        break;
                                    }
                                    joined_channels.remove(&ch);
                                    let _ = event_tx.send(ShardInternalEvent::Parted(ch)).await;
                                }

                                // 2. JOIN missing channels respecting 16 JOINs / 10s rate limit
                                let now = Instant::now();
                                while let Some(&front) = join_timestamps.front() {
                                    if now.duration_since(front) >= Duration::from_secs(JOIN_WINDOW_SECS) {
                                        join_timestamps.pop_front();
                                    } else {
                                        break;
                                    }
                                }
                                let to_join: Vec<String> = desired_channels
                                    .difference(&joined_channels)
                                    .cloned()
                                    .collect();
                                for ch in to_join {
                                    if join_timestamps.len() >= MAX_JOINS_PER_WINDOW {
                                        break;
                                    }
                                    if write.send(Message::Text(format!("JOIN #{ch}\r\n").into())).await.is_err() {
                                        break;
                                    }
                                    joined_channels.insert(ch.clone());
                                    join_timestamps.push_back(Instant::now());
                                    let _ = event_tx.send(ShardInternalEvent::Joined(ch)).await;
                                }
                            }
                            cmd = cmd_rx.recv() => {
                                match cmd {
                                    Some(ShardCmd::Sync(chs)) => {
                                        desired_channels = chs;
                                    }
                                    Some(ShardCmd::Shutdown) | None => {
                                        for ch in joined_channels.drain() {
                                            let _ = event_tx.send(ShardInternalEvent::Parted(ch)).await;
                                        }
                                        let _ = write.close().await;
                                        let _ = event_tx.send(ShardInternalEvent::Disconnected(shard_id, Vec::new())).await;
                                        return;
                                    }
                                }
                            }
                            frame = read.next() => {
                                match frame {
                                    Some(Ok(Message::Text(text))) => {
                                        last_server_activity = Instant::now();
                                        let mut should_reconnect = false;
                                        for raw_line in text.split("\r\n") {
                                            let line = raw_line.trim();
                                            if line.is_empty() {
                                                continue;
                                            }
                                            if line.starts_with("PING") {
                                                let pong = line.replacen("PING", "PONG", 1);
                                                if write.send(Message::Text(format!("{pong}\r\n").into())).await.is_err() {
                                                    should_reconnect = true;
                                                    break;
                                                }
                                                continue;
                                            }
                                            if let Some(parsed) = parse_irc_line(line) {
                                                match parsed {
                                                    ParsedIrc::Reconnect => {
                                                        should_reconnect = true;
                                                        break;
                                                    }
                                                    ParsedIrc::Event(IrcEvent::PrivMsg {
                                                        channel,
                                                        user_id,
                                                        username,
                                                        text,
                                                        emotes,
                                                        is_privileged_announcer,
                                                    }) => {
                                                        let _ = event_tx.send(ShardInternalEvent::PrivMsg {
                                                            channel,
                                                            user_id,
                                                            username,
                                                            text,
                                                            emotes,
                                                            is_privileged_announcer,
                                                        }).await;
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                        if should_reconnect {
                                            break;
                                        }
                                    }
                                    Some(Ok(Message::Ping(payload))) => {
                                        last_server_activity = Instant::now();
                                        if write.send(Message::Pong(payload)).await.is_err() {
                                            break;
                                        }
                                    }
                                    Some(Ok(Message::Close(_))) | None => {
                                        break;
                                    }
                                    Some(Err(err)) => {
                                        tracing::warn!("Radar IRC shard #{shard_id} read error: {err}");
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }

                    let lost: Vec<String> = joined_channels.drain().collect();
                    let _ = event_tx
                        .send(ShardInternalEvent::Disconnected(shard_id, lost))
                        .await;
                }
                Err(err) => {
                    tracing::warn!("Radar IRC shard #{shard_id} connect error: {err}");
                    let _ = event_tx
                        .send(ShardInternalEvent::Disconnected(shard_id, Vec::new()))
                        .await;
                }
            }

            if desired_channels.is_empty() {
                continue;
            }

            let base = 2000u64.saturating_mul(1u64 << backoff_attempt.min(5));
            backoff_attempt = backoff_attempt.saturating_add(1);
            let jitter: u64 = rand::thread_rng().gen_range(0..=1000);
            let delay_ms = (base + jitter).min(45_000);

            tokio::select! {
                _ = sleep(Duration::from_millis(delay_ms)) => {}
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(ShardCmd::Sync(chs)) => desired_channels = chs,
                        Some(ShardCmd::Shutdown) | None => return,
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_expected_shard_counts() {
        assert_eq!(compute_shard_count(0), 0);
        assert_eq!(compute_shard_count(1), 1);
        assert_eq!(compute_shard_count(85), 1);
        assert_eq!(compute_shard_count(86), 2);
        assert_eq!(compute_shard_count(150), 2);
        assert_eq!(compute_shard_count(255), 3);
        assert_eq!(compute_shard_count(300), 4);
    }

    #[test]
    fn generates_valid_justinfan_nickname() {
        let nick = generate_justinfan_nick();
        assert!(nick.starts_with("justinfan"));
        assert_eq!(nick.len(), "justinfan".len() + 5);
        assert!(nick["justinfan".len()..].chars().all(|c| c.is_ascii_digit()));
    }
}
