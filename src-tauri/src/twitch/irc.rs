use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use tokio::sync::mpsc;
use tokio::time::{sleep, Instant};
use tokio_tungstenite::{connect_async, tungstenite::Message};

use crate::storage::secrets::StoredSession;
use crate::twitch::constants::IRC_WS_URL;

/// Safe join rate below Twitch's 20 JOINs / 10s limit.
const MAX_JOINS_PER_WINDOW: usize = 15;
const JOIN_WINDOW_SECS: u64 = 10;
/// Minimum spacing between outgoing PRIVMSG frames to avoid Twitch chat rate limits.
const MIN_PRIVMSG_SPACING_MS: u64 = 1200;

#[derive(Debug, Clone)]
pub enum IrcCommand {
    /// Replace the desired set of online channels to listen to (lowercase logins).
    SyncChannels(HashSet<String>),
    /// Queue a single PRIVMSG to a joined channel.
    SendPrivMsg { channel: String, message: String },
    /// Update OAuth credentials (reconnects if account/token changed).
    UpdateSession(Option<StoredSession>),
    /// Gracefully stop the IRC WebSocket client.
    Shutdown,
}

#[derive(Debug, Clone)]
pub enum IrcEvent {
    Connected,
    Disconnected(String),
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
    Notice {
        channel: Option<String>,
        msg_id: Option<String>,
        message: String,
    },
    PrivMsgSent {
        channel: String,
        message: String,
    },
    UserState {
        channel: String,
        is_subscribed: bool,
    },
}

/// Spawns ONE single multiplexed IRC WebSocket client (`wss://irc-ws.chat.twitch.tv:443`).
/// Stores zero chat history; parses frames on the fly and emits lightweight `IrcEvent`s.
pub fn spawn_irc_client(
    mut cmd_rx: mpsc::Receiver<IrcCommand>,
    event_tx: mpsc::Sender<IrcEvent>,
) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let mut session: Option<StoredSession> = None;
        let mut desired_channels: HashSet<String> = HashSet::new();
        let mut pending_privmsgs: VecDeque<(String, String)> = VecDeque::new();
        let mut backoff_attempt: u32 = 0;

        loop {
            // Stay completely idle (0 sockets open) when unauthenticated or no channels need monitoring
            while session.is_none() || desired_channels.is_empty() {
                match cmd_rx.recv().await {
                    Some(IrcCommand::UpdateSession(s)) => session = s,
                    Some(IrcCommand::SyncChannels(chs)) => {
                        desired_channels = chs.into_iter().map(|c| c.to_lowercase()).collect();
                    }
                    Some(IrcCommand::SendPrivMsg { .. }) => {
                        // Drop stale messages if not connected
                    }
                    Some(IrcCommand::Shutdown) | None => return,
                }
            }

            let active_session = session.clone().unwrap();

            match connect_async(IRC_WS_URL).await {
                Ok((ws_stream, _)) => {
                    backoff_attempt = 0;
                    tracing::info!("Connected to Twitch multiplexed IRC WebSocket");
                    let (mut write, mut read) = ws_stream.split();

                    // Authenticate & enable IRCv3 tags + commands (needed for user-id & NOTICE msg-id)
                    let auth_frames = [
                        "CAP REQ :twitch.tv/tags twitch.tv/commands".to_string(),
                        format!("PASS oauth:{}", active_session.access_token),
                        format!("NICK {}", active_session.login.to_lowercase()),
                    ];
                    let mut auth_ok = true;
                    for line in auth_frames {
                        if write.send(Message::Text(format!("{line}\r\n").into())).await.is_err() {
                            auth_ok = false;
                            break;
                        }
                    }
                    if !auth_ok {
                        continue;
                    }

                    let _ = event_tx.send(IrcEvent::Connected).await;

                    let mut joined_channels: HashSet<String> = HashSet::new();
                    let mut join_timestamps: VecDeque<Instant> = VecDeque::new();
                    let mut last_privmsg_sent = Instant::now() - Duration::from_secs(5);
                    let mut last_server_activity = Instant::now();
                    let mut pump_tick = tokio::time::interval(Duration::from_millis(400));
                    let mut ping_tick = tokio::time::interval(Duration::from_secs(120));

                    loop {
                        tokio::select! {
                            _ = ping_tick.tick() => {
                                if last_server_activity.elapsed() > Duration::from_secs(300) {
                                    tracing::warn!("IRC keepalive timeout; reconnecting.");
                                    break;
                                }
                                if write.send(Message::Text("PING :tmi.twitch.tv\r\n".into())).await.is_err() {
                                    break;
                                }
                            }
                            _ = pump_tick.tick() => {
                                // Disconnect cleanly if no channels need IRC monitoring anymore
                                if desired_channels.is_empty() {
                                    for ch in joined_channels.drain() {
                                        let _ = write.send(Message::Text(format!("PART #{ch}\r\n").into())).await;
                                        let _ = event_tx.send(IrcEvent::Parted(ch)).await;
                                    }
                                    let _ = write.close().await;
                                    break;
                                }

                                // 1. PART channels no longer live/monitored
                                let to_part: Vec<String> = joined_channels
                                    .difference(&desired_channels)
                                    .cloned()
                                    .collect();
                                for ch in to_part {
                                    if write.send(Message::Text(format!("PART #{ch}\r\n").into())).await.is_err() {
                                        break;
                                    }
                                    joined_channels.remove(&ch);
                                    let _ = event_tx.send(IrcEvent::Parted(ch)).await;
                                }

                                // 2. JOIN missing desired channels respecting 15/10s rate limit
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
                                    let _ = event_tx.send(IrcEvent::Joined(ch)).await;
                                }

                                // 3. Drain queued PRIVMSG respecting outgoing spacing
                                if !pending_privmsgs.is_empty()
                                    && last_privmsg_sent.elapsed() >= Duration::from_millis(MIN_PRIVMSG_SPACING_MS)
                                {
                                    if let Some((ch, msg)) = pending_privmsgs.pop_front() {
                                        let sanitized = msg.replace(['\r', '\n'], " ");
                                        let wire = format!("PRIVMSG #{ch} :{sanitized}\r\n");
                                        if write.send(Message::Text(wire.into())).await.is_err() {
                                            break;
                                        }
                                        last_privmsg_sent = Instant::now();
                                        let _ = event_tx.send(IrcEvent::PrivMsgSent {
                                            channel: ch,
                                            message: sanitized,
                                        }).await;
                                    }
                                }
                            }
                            cmd = cmd_rx.recv() => {
                                match cmd {
                                    Some(IrcCommand::SyncChannels(chs)) => {
                                        desired_channels = chs.into_iter().map(|c| c.to_lowercase()).collect();
                                    }
                                    Some(IrcCommand::SendPrivMsg { channel, message }) => {
                                        pending_privmsgs.push_back((channel.to_lowercase(), message));
                                    }
                                    Some(IrcCommand::UpdateSession(new_sess)) => {
                                        let changed = match &new_sess {
                                            Some(s) => s.access_token != active_session.access_token || s.login != active_session.login,
                                            None => true,
                                        };
                                        session = new_sess;
                                        if changed {
                                            let _ = write.close().await;
                                            break;
                                        }
                                    }
                                    Some(IrcCommand::Shutdown) | None => {
                                        let _ = write.close().await;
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
                                                        tracing::info!("Twitch IRC requested RECONNECT");
                                                        should_reconnect = true;
                                                        break;
                                                    }
                                                    ParsedIrc::Event(ev) => {
                                                        let _ = event_tx.send(ev).await;
                                                    }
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
                                        tracing::warn!("IRC WebSocket closed.");
                                        break;
                                    }
                                    Some(Err(err)) => {
                                        tracing::warn!("IRC WebSocket error: {err}");
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }

                    let _ = event_tx
                        .send(IrcEvent::Disconnected("IRC disconnected".to_string()))
                        .await;
                }
                Err(err) => {
                    tracing::warn!("IRC connection error: {err}");
                    let _ = event_tx
                        .send(IrcEvent::Disconnected(err.to_string()))
                        .await;
                }
            }

            if session.is_none() || desired_channels.is_empty() {
                continue;
            }

            let base = 1500u64.saturating_mul(1u64 << backoff_attempt.min(5));
            backoff_attempt = backoff_attempt.saturating_add(1);
            let jitter: u64 = rand::thread_rng().gen_range(0..=800);
            let delay_ms = (base + jitter).min(45_000);

            tokio::select! {
                _ = sleep(Duration::from_millis(delay_ms)) => {}
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(IrcCommand::UpdateSession(s)) => session = s,
                        Some(IrcCommand::SyncChannels(chs)) => {
                            desired_channels = chs.into_iter().map(|c| c.to_lowercase()).collect();
                        }
                        Some(IrcCommand::SendPrivMsg { channel, message }) => {
                            pending_privmsgs.push_back((channel.to_lowercase(), message));
                        }
                        Some(IrcCommand::Shutdown) | None => return,
                    }
                }
            }
        }
    })
}

#[derive(Debug)]
pub enum ParsedIrc {
    Reconnect,
    Event(IrcEvent),
}

/// Zero-allocation-friendly IRCv3 line parser for Twitch PRIVMSG, NOTICE, and RECONNECT frames.
pub fn parse_irc_line(line: &str) -> Option<ParsedIrc> {
    let mut rest = line.trim();
    let mut tags: HashMap<&str, &str> = HashMap::new();

    // 1. Optional IRCv3 tags section (@key=val;...)
    if let Some(after_at) = rest.strip_prefix('@') {
        let (tag_str, remainder) = after_at.split_once(' ')?;
        for pair in tag_str.split(';') {
            if let Some((k, v)) = pair.split_once('=') {
                tags.insert(k, v);
            }
        }
        rest = remainder.trim_start();
    }

    // 2. Optional prefix (:nick!user@host)
    let mut prefix: Option<&str> = None;
    if let Some(after_colon) = rest.strip_prefix(':') {
        let (pfx, remainder) = after_colon.split_once(' ')?;
        prefix = Some(pfx);
        rest = remainder.trim_start();
    }

    // 3. Command + parameters
    let (cmd, params) = match rest.split_once(' ') {
        Some((c, p)) => (c, p),
        None => (rest, ""),
    };

    match cmd {
        "RECONNECT" => Some(ParsedIrc::Reconnect),
        "PRIVMSG" => {
            let (target, msg_part) = params.split_once(" :")?;
            let channel = target.trim().trim_start_matches('#').to_lowercase();
            let username = prefix
                .and_then(|p| p.split('!').next())
                .unwrap_or_default()
                .to_lowercase();
            let user_id = tags
                .get("user-id")
                .copied()
                .filter(|s| !s.is_empty())
                .unwrap_or(&username)
                .to_string();
            let emotes = tags.get("emotes").copied().unwrap_or_default().to_string();
            let is_privileged_announcer = is_privileged_irc_sender(
                &username,
                tags.get("mod").copied().unwrap_or_default(),
                tags.get("badges").copied().unwrap_or_default(),
            );

            Some(ParsedIrc::Event(IrcEvent::PrivMsg {
                channel,
                user_id,
                username,
                text: msg_part.to_string(),
                emotes,
                is_privileged_announcer,
            }))
        }
        "NOTICE" => {
            let (target, msg_part) = params.split_once(" :")?;
            let clean_target = target.trim().trim_start_matches('#');
            let channel = if clean_target.is_empty() || clean_target == "*" {
                None
            } else {
                Some(clean_target.to_lowercase())
            };
            let msg_id = tags
                .get("msg-id")
                .copied()
                .filter(|s| !s.is_empty())
                .map(String::from);

            Some(ParsedIrc::Event(IrcEvent::Notice {
                channel,
                msg_id,
                message: msg_part.to_string(),
            }))
        }
        "USERSTATE" => {
            let channel = params
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .trim()
                .trim_start_matches('#')
                .to_lowercase();
            if channel.is_empty() {
                return None;
            }
            let sub_tag = tags.get("subscriber").copied().unwrap_or_default() == "1";
            let badges_sub = tags
                .get("badges")
                .copied()
                .unwrap_or_default()
                .split(',')
                .any(|b| b.starts_with("subscriber/") || b.starts_with("founder/"));
            Some(ParsedIrc::Event(IrcEvent::UserState {
                channel,
                is_subscribed: sub_tag || badges_sub,
            }))
        }
        _ => None,
    }
}

/// Checks whether a chat sender is the broadcaster, a channel moderator, or a known giveaway bot.
pub fn is_privileged_irc_sender(username: &str, mod_tag: &str, badges_tag: &str) -> bool {
    if mod_tag == "1" {
        return true;
    }
    if badges_tag.split(',').any(|b| {
        b.starts_with("broadcaster/") || b.starts_with("moderator/")
    }) {
        return true;
    }
    matches!(
        username,
        "streamelements"
            | "nightbot"
            | "wizebot"
            | "streamlabs"
            | "fossabot"
            | "moobot"
            | "botrix"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_twitch_privmsg_with_tags() {
        let raw = "@badge-info=;badges=moderator/1;color=#1E90FF;display-name=Alice;emotes=25:0-4;mod=1;user-id=424242 :alice!alice@alice.tmi.twitch.tv PRIVMSG #streamer_one :!giveaway";
        match parse_irc_line(raw) {
            Some(ParsedIrc::Event(IrcEvent::PrivMsg {
                channel,
                user_id,
                username,
                text,
                emotes,
                is_privileged_announcer,
            })) => {
                assert_eq!(channel, "streamer_one");
                assert_eq!(user_id, "424242");
                assert_eq!(username, "alice");
                assert_eq!(text, "!giveaway");
                assert_eq!(emotes, "25:0-4");
                assert!(is_privileged_announcer);
            }
            other => panic!("Unexpected parse result: {other:?}"),
        }
    }

    #[test]
    fn parses_twitch_notice_followers_only() {
        let raw = "@msg-id=msg_followers_only :tmi.twitch.tv NOTICE #streamer_one :This room is in followers-only mode.";
        match parse_irc_line(raw) {
            Some(ParsedIrc::Event(IrcEvent::Notice {
                channel,
                msg_id,
                message,
            })) => {
                assert_eq!(channel.as_deref(), Some("streamer_one"));
                assert_eq!(msg_id.as_deref(), Some("msg_followers_only"));
                assert!(message.contains("followers-only"));
            }
            other => panic!("Unexpected parse result: {other:?}"),
        }
    }

    #[test]
    fn parses_reconnect_frame() {
        assert!(matches!(
            parse_irc_line(":tmi.twitch.tv RECONNECT"),
            Some(ParsedIrc::Reconnect)
        ));
    }

    #[test]
    fn parses_twitch_userstate_subscriber_and_founder() {
        let sub_raw = "@badge-info=subscriber/12;badges=subscriber/12;color=#00FF7F;display-name=Me;subscriber=1 :tmi.twitch.tv USERSTATE #streamer_one";
        match parse_irc_line(sub_raw) {
            Some(ParsedIrc::Event(IrcEvent::UserState {
                channel,
                is_subscribed,
            })) => {
                assert_eq!(channel, "streamer_one");
                assert!(is_subscribed);
            }
            other => panic!("Unexpected parse result: {other:?}"),
        }

        let founder_raw = "@badges=founder/0;subscriber=0 :tmi.twitch.tv USERSTATE #streamer_two";
        match parse_irc_line(founder_raw) {
            Some(ParsedIrc::Event(IrcEvent::UserState {
                channel,
                is_subscribed,
            })) => {
                assert_eq!(channel, "streamer_two");
                assert!(is_subscribed);
            }
            other => panic!("Unexpected parse result: {other:?}"),
        }

        let nonsub_raw = "@badges=;subscriber=0 :tmi.twitch.tv USERSTATE #streamer_three";
        match parse_irc_line(nonsub_raw) {
            Some(ParsedIrc::Event(IrcEvent::UserState {
                channel,
                is_subscribed,
            })) => {
                assert_eq!(channel, "streamer_three");
                assert!(!is_subscribed);
            }
            other => panic!("Unexpected parse result: {other:?}"),
        }
    }
}
