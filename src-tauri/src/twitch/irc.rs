use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use rand::Rng;
use tokio::sync::mpsc;
use tokio::time::{sleep, Instant};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, http::HeaderValue, Message},
};

use crate::storage::secrets::StoredSession;
use crate::twitch::constants::{
    CLIENT_ID_DEVICE_TV, CLIENT_ID_WEB, DEFAULT_USER_AGENT, IRC_WS_URL,
};

/// Spaced delay between outgoing `JOIN` commands (~15 JOINs / 10s, safely under Twitch's 20 / 10s cap).
const JOIN_SPACING_MS: u64 = 650;
/// Maximum time to wait for Twitch `366` / `USERSTATE` / `ROOMSTATE` confirmation after sending `JOIN` before retrying.
const JOIN_CONFIRM_TIMEOUT_SECS: u64 = 30;
/// Maximum time to wait for Twitch `001` welcome after sending `PASS`/`NICK`/`USER`.
const AUTH_WELCOME_TIMEOUT_SECS: u64 = 15;
/// Active IRC keepalive `PING :tmi.twitch.tv` interval (detects half-open TCP / NAT drops fast).
const PING_INTERVAL_SECS: u64 = 60;
/// Maximum time to wait for Twitch's `PONG` after sending `PING` before forcing clean reconnect.
const PONG_TIMEOUT_SECS: u64 = 20;
/// Force clean reconnect if zero server traffic is observed for 150 seconds.
const INACTIVITY_TIMEOUT_SECS: u64 = 150;
/// Minimum spacing between outgoing PRIVMSG frames to avoid Twitch chat rate limits.
const MIN_PRIVMSG_SPACING_MS: u64 = 1200;

#[derive(Debug, Clone)]
pub enum IrcCommand {
    /// Replace the priority-ordered list of channels to join (lowercase logins:
    /// Slot 1 & Slot 2 first, then other live channels, then offline non-paused channels).
    SyncChannels(Vec<String>),
    /// Force a clean `PART` + queued `JOIN` for a single channel if live chatters verification
    /// detects a ghost/dropped room membership.
    RejoinChannel(String),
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
    /// Emitted only upon receiving Twitch's `:tmi.twitch.tv 001 <user>` welcome.
    Authenticated(String),
    /// Emitted when OAuth credentials are invalid, missing `chat:read`, or rejected by Twitch IRC.
    AuthFailed(String),
    Disconnected(String),
    /// Emitted when `JOIN #<channel>` has been sent and we are awaiting `366` / `USERSTATE` / `ROOMSTATE`.
    JoinQueued(String),
    /// Emitted ONLY upon real Twitch room join confirmation (`366` End of /NAMES, `USERSTATE`, or `ROOMSTATE`).
    Joined(String),
    /// Emitted after an intentional local `PART`.
    Parted(String),
    /// Emitted when Twitch unexpectedly sends a `PART` for our own account (auto-rejoined).
    ServerParted(String),
    /// Emitted upon receiving `PONG` in reply to our active keepalive `PING`, confirming live persistence.
    KeepalivePong {
        joined_count: usize,
        rtt_ms: u64,
    },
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

/// Strips any repeated `oauth:` / `OAuth ` / `Bearer ` prefixes and surrounding quotes/whitespace
/// so `PASS oauth:<token>` is never malformed or double-prefixed (`oauth:oauth:...`).
pub fn sanitize_irc_oauth_token(raw: &str) -> String {
    let mut cur = raw.trim().trim_matches('"').trim_matches('\'').trim();
    loop {
        let lower = cur.to_ascii_lowercase();
        if lower.starts_with("oauth:") {
            cur = cur[6..].trim();
        } else if lower.starts_with("oauth ") {
            cur = cur[6..].trim();
        } else if lower.starts_with("bearer ") {
            cur = cur[7..].trim();
        } else {
            break;
        }
    }
    cur.to_string()
}

/// Checks whether the stored Twitch session carries `chat:read` permission for authenticated IRC
/// (first-party Twitch TV / Web sessions have empty `scopes` and implicitly hold full chat scopes).
pub fn session_has_chat_read(session: &StoredSession) -> bool {
    let explicit = session
        .scopes
        .iter()
        .any(|s| s == "chat:read" || s == "chat_login");
    let implicit_first_party = session.scopes.is_empty()
        && (session.client_id == CLIENT_ID_DEVICE_TV || session.client_id == CLIENT_ID_WEB);
    explicit || implicit_first_party
}

fn normalize_channel_order(channels: Vec<String>) -> (Vec<String>, HashSet<String>) {
    let mut ordered = Vec::with_capacity(channels.len());
    let mut set = HashSet::with_capacity(channels.len());
    for ch in channels {
        let clean = ch.trim().trim_start_matches('#').to_lowercase();
        if !clean.is_empty() && set.insert(clean.clone()) {
            ordered.push(clean);
        }
    }
    (ordered, set)
}

/// Spawns ONE single authenticated multiplexed IRC WebSocket client (`wss://irc-ws.chat.twitch.tv:443`).
/// Never uses `justinfan` anonymous logins; always authenticates with the user's real Twitch account
/// (`CAP REQ :twitch.tv/membership twitch.tv/tags twitch.tv/commands`, `PASS oauth:<token>`, `NICK <login>`),
/// waits for `001` welcome, drains a prioritized `JOIN` queue spaced by 650 ms, and confirms presence
/// strictly upon `366` / `USERSTATE`.
pub fn spawn_irc_client(
    mut cmd_rx: mpsc::Receiver<IrcCommand>,
    event_tx: mpsc::Sender<IrcEvent>,
) -> tauri::async_runtime::JoinHandle<()> {
    tauri::async_runtime::spawn(async move {
        let mut session: Option<StoredSession> = None;
        let mut desired_order: Vec<String> = Vec::new();
        let mut desired_set: HashSet<String> = HashSet::new();
        let mut pending_privmsgs: VecDeque<(String, String)> = VecDeque::new();
        let mut backoff_attempt: u32 = 0;
        let mut auth_blocked_token: Option<String> = None;

        loop {
            // Wait cleanly until we have a valid authenticated session and at least one channel to join
            while session.is_none()
                || desired_order.is_empty()
                || (session.as_ref().map(|s| s.access_token.as_str())
                    == auth_blocked_token.as_deref()
                    && auth_blocked_token.is_some())
            {
                match cmd_rx.recv().await {
                    Some(IrcCommand::UpdateSession(s)) => {
                        if s.as_ref().map(|x| x.access_token.as_str())
                            != auth_blocked_token.as_deref()
                        {
                            auth_blocked_token = None;
                        }
                        session = s;
                    }
                    Some(IrcCommand::SyncChannels(chs)) => {
                        let (ord, set) = normalize_channel_order(chs);
                        desired_order = ord;
                        desired_set = set;
                    }
                    Some(IrcCommand::RejoinChannel(_)) | Some(IrcCommand::SendPrivMsg { .. }) => {}
                    Some(IrcCommand::Shutdown) | None => return,
                }
            }

            let active_session = session.clone().unwrap();
            let clean_token = sanitize_irc_oauth_token(&active_session.access_token);
            let nick = active_session.login.trim().to_lowercase();

            // Never fall back to anonymous `justinfan` on the main authenticated IRC client
            if clean_token.is_empty() || nick.is_empty() || nick.starts_with("justinfan") {
                let reason = "Empty OAuth token or invalid Twitch login".to_string();
                tracing::warn!("Authenticated IRC aborted: {reason}");
                auth_blocked_token = Some(active_session.access_token.clone());
                let _ = event_tx.send(IrcEvent::AuthFailed(reason)).await;
                continue;
            }
            if !session_has_chat_read(&active_session) {
                let reason = "OAuth token lacks required chat:read scope".to_string();
                tracing::warn!("Authenticated IRC aborted: {reason}");
                auth_blocked_token = Some(active_session.access_token.clone());
                let _ = event_tx.send(IrcEvent::AuthFailed(reason)).await;
                continue;
            }

            let mut disconnect_reason = "IRC disconnected".to_string();
            let mut fast_reconnect = false;

            let ws_request = match build_irc_ws_request(IRC_WS_URL) {
                Ok(req) => req,
                Err(err) => {
                    tracing::warn!("IRC WebSocket request build error: {err}");
                    let _ = event_tx.send(IrcEvent::Disconnected(err)).await;
                    continue;
                }
            };

            match connect_async(ws_request).await {
                Ok((ws_stream, _)) => {
                    backoff_attempt = 0;
                    tracing::info!("Connected to Twitch authenticated IRC WebSocket as {nick}");
                    let (mut write, mut read) = ws_stream.split();

                    // 1. Request full IRCv3 capabilities BEFORE PASS/NICK/USER (matches Twitch Web & Chatterino)
                    let auth_frames = build_irc_handshake_frames(&clean_token, &nick);
                    let mut handshake_sent = true;
                    for line in auth_frames {
                        if write
                            .send(Message::Text(format!("{line}\r\n").into()))
                            .await
                            .is_err()
                        {
                            handshake_sent = false;
                            disconnect_reason = "Failed to send IRC handshake frames".to_string();
                            break;
                        }
                    }
                    if !handshake_sent {
                        let _ = event_tx
                            .send(IrcEvent::Disconnected(disconnect_reason))
                            .await;
                        continue;
                    }

                    let _ = event_tx.send(IrcEvent::Connected).await;

                    let mut authenticated = false;
                    let connected_at = Instant::now();
                    let mut confirmed_joined: HashSet<String> = HashSet::new();
                    let mut in_flight_joins: HashMap<String, Instant> = HashMap::new();
                    let mut last_join_sent = Instant::now() - Duration::from_secs(5);
                    let mut last_privmsg_sent = Instant::now() - Duration::from_secs(5);
                    let mut last_server_activity = Instant::now();
                    let mut pending_pong_since: Option<Instant> = None;
                    let mut pump_tick = tokio::time::interval(Duration::from_millis(200));
                    let mut ping_tick = tokio::time::interval(Duration::from_secs(PING_INTERVAL_SECS));
                    ping_tick.reset();

                    loop {
                        tokio::select! {
                            _ = ping_tick.tick() => {
                                if let Some(sent_at) = pending_pong_since {
                                    if sent_at.elapsed() >= Duration::from_secs(PONG_TIMEOUT_SECS) {
                                        disconnect_reason = format!("IRC keepalive PONG timeout ({PONG_TIMEOUT_SECS}s)");
                                        tracing::warn!("{disconnect_reason}; reconnecting.");
                                        break;
                                    }
                                }
                                if last_server_activity.elapsed() >= Duration::from_secs(INACTIVITY_TIMEOUT_SECS) {
                                    disconnect_reason = format!("IRC inactivity timeout ({INACTIVITY_TIMEOUT_SECS}s)");
                                    tracing::warn!("{disconnect_reason}; reconnecting.");
                                    break;
                                }
                                if pending_pong_since.is_none() {
                                    if write.send(Message::Text("PING :tmi.twitch.tv\r\n".into())).await.is_err() {
                                        disconnect_reason = "Failed to send IRC keepalive PING".to_string();
                                        break;
                                    }
                                    pending_pong_since = Some(Instant::now());
                                }
                            }
                            _ = pump_tick.tick() => {
                                if !authenticated {
                                    if connected_at.elapsed() >= Duration::from_secs(AUTH_WELCOME_TIMEOUT_SECS) {
                                        disconnect_reason = "IRC authentication welcome (001) timeout".to_string();
                                        tracing::warn!("{disconnect_reason}; reconnecting.");
                                        break;
                                    }
                                    continue;
                                }

                                if let Some(sent_at) = pending_pong_since {
                                    if sent_at.elapsed() >= Duration::from_secs(PONG_TIMEOUT_SECS) {
                                        disconnect_reason = format!("IRC keepalive PONG timeout ({PONG_TIMEOUT_SECS}s)");
                                        tracing::warn!("{disconnect_reason}; reconnecting.");
                                        break;
                                    }
                                }

                                if last_server_activity.elapsed() >= Duration::from_secs(INACTIVITY_TIMEOUT_SECS) {
                                    disconnect_reason = format!("IRC inactivity timeout ({INACTIVITY_TIMEOUT_SECS}s)");
                                    tracing::warn!("{disconnect_reason}; reconnecting.");
                                    break;
                                }

                                // Disconnect cleanly if no channels need IRC monitoring anymore
                                if desired_order.is_empty() {
                                    for ch in confirmed_joined.drain() {
                                        let _ = write.send(Message::Text(format!("PART #{ch}\r\n").into())).await;
                                        let _ = event_tx.send(IrcEvent::Parted(ch)).await;
                                    }
                                    in_flight_joins.clear();
                                    let _ = write.close().await;
                                    disconnect_reason = "No active IRC channels".to_string();
                                    break;
                                }

                                // 1. PART channels no longer in desired_set (properly break outer loop on write error!)
                                let to_part: Vec<String> = confirmed_joined
                                    .difference(&desired_set)
                                    .cloned()
                                    .collect();
                                let mut part_write_failed = false;
                                for ch in to_part {
                                    if write.send(Message::Text(format!("PART #{ch}\r\n").into())).await.is_err() {
                                        disconnect_reason = "IRC write failed during PART".to_string();
                                        part_write_failed = true;
                                        break;
                                    }
                                    confirmed_joined.remove(&ch);
                                    in_flight_joins.remove(&ch);
                                    let _ = event_tx.send(IrcEvent::Parted(ch)).await;
                                }
                                if part_write_failed {
                                    break;
                                }
                                in_flight_joins.retain(|ch, _| desired_set.contains(ch));

                                // 2. Re-queue any in-flight JOIN that was never confirmed within 30s
                                let now = Instant::now();
                                in_flight_joins.retain(|ch, sent_at| {
                                    let timed_out = now.duration_since(*sent_at) >= Duration::from_secs(JOIN_CONFIRM_TIMEOUT_SECS);
                                    if timed_out {
                                        tracing::warn!("IRC JOIN confirmation timed out for #{ch}; retrying via queue.");
                                    }
                                    !timed_out
                                });

                                // 3. Drain prioritized JOIN queue strictly spaced by 650ms (Slot 1 & 2 first!)
                                if last_join_sent.elapsed() >= Duration::from_millis(JOIN_SPACING_MS) {
                                    if let Some(next_ch) = desired_order.iter().find(|ch| {
                                        !confirmed_joined.contains(*ch) && !in_flight_joins.contains_key(*ch)
                                    }).cloned() {
                                        if write.send(Message::Text(format!("JOIN #{next_ch}\r\n").into())).await.is_err() {
                                            disconnect_reason = format!("IRC write failed during JOIN #{next_ch}");
                                            break;
                                        }
                                        last_join_sent = Instant::now();
                                        in_flight_joins.insert(next_ch.clone(), last_join_sent);
                                        let _ = event_tx.send(IrcEvent::JoinQueued(next_ch)).await;
                                    }
                                }

                                // 4. Drain queued PRIVMSG respecting outgoing spacing
                                if !pending_privmsgs.is_empty()
                                    && last_privmsg_sent.elapsed() >= Duration::from_millis(MIN_PRIVMSG_SPACING_MS)
                                {
                                    if let Some((ch, msg)) = pending_privmsgs.pop_front() {
                                        let sanitized = msg.replace(['\r', '\n'], " ");
                                        let wire = format!("PRIVMSG #{ch} :{sanitized}\r\n");
                                        if write.send(Message::Text(wire.into())).await.is_err() {
                                            disconnect_reason = "IRC write failed during PRIVMSG".to_string();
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
                                        let (ord, set) = normalize_channel_order(chs);
                                        desired_order = ord;
                                        desired_set = set;
                                    }
                                    Some(IrcCommand::RejoinChannel(raw_ch)) => {
                                        let ch = raw_ch.trim().trim_start_matches('#').to_lowercase();
                                        if authenticated && !ch.is_empty() && desired_set.contains(&ch) {
                                            tracing::info!("Forcing clean IRC PART+JOIN refresh for #{ch}");
                                            if write.send(Message::Text(format!("PART #{ch}\r\n").into())).await.is_err() {
                                                disconnect_reason = format!("IRC write failed during RejoinChannel PART #{ch}");
                                                break;
                                            }
                                            confirmed_joined.remove(&ch);
                                            in_flight_joins.remove(&ch);
                                        }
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
                                            auth_blocked_token = None;
                                            let _ = write.close().await;
                                            disconnect_reason = "Session updated".to_string();
                                            fast_reconnect = true;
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
                                        for raw_line in text.lines() {
                                            let line = raw_line.trim();
                                            if line.is_empty() {
                                                continue;
                                            }
                                            if line.starts_with("PING") {
                                                let pong = if line == "PING" {
                                                    "PONG :tmi.twitch.tv".to_string()
                                                } else {
                                                    line.replacen("PING", "PONG", 1)
                                                };
                                                if write.send(Message::Text(format!("{pong}\r\n").into())).await.is_err() {
                                                    disconnect_reason = "Failed to reply PONG".to_string();
                                                    should_reconnect = true;
                                                    break;
                                                }
                                                continue;
                                            }
                                            if let Some(parsed) = parse_irc_line(line) {
                                                match parsed {
                                                    ParsedIrc::Pong => {
                                                        if let Some(sent_at) = pending_pong_since.take() {
                                                            let rtt_ms = sent_at.elapsed().as_millis() as u64;
                                                            let _ = event_tx.send(IrcEvent::KeepalivePong {
                                                                joined_count: confirmed_joined.len(),
                                                                rtt_ms,
                                                            }).await;
                                                        }
                                                    }
                                                    ParsedIrc::Welcome(welcome_user) => {
                                                        if !authenticated {
                                                            authenticated = true;
                                                            let resolved_user = if welcome_user.is_empty() {
                                                                nick.clone()
                                                            } else {
                                                                welcome_user
                                                            };
                                                            tracing::info!("Twitch IRC authenticated as {resolved_user} (001 Welcome)");
                                                            let _ = event_tx.send(IrcEvent::Authenticated(resolved_user)).await;
                                                        }
                                                    }
                                                    ParsedIrc::AuthFailed(err_msg) => {
                                                        tracing::error!("Twitch IRC authentication failed: {err_msg}");
                                                        auth_blocked_token = Some(active_session.access_token.clone());
                                                        disconnect_reason = err_msg.clone();
                                                        let _ = event_tx.send(IrcEvent::AuthFailed(err_msg)).await;
                                                        should_reconnect = true;
                                                        break;
                                                    }
                                                    ParsedIrc::EndOfNames(ch) => {
                                                        in_flight_joins.remove(&ch);
                                                        if desired_set.contains(&ch) && confirmed_joined.insert(ch.clone()) {
                                                            tracing::info!("IRC confirmed presence (366) in #{ch}");
                                                            let _ = event_tx.send(IrcEvent::Joined(ch)).await;
                                                        }
                                                    }
                                                    ParsedIrc::RoomState(ch) => {
                                                        in_flight_joins.remove(&ch);
                                                        if desired_set.contains(&ch) && confirmed_joined.insert(ch.clone()) {
                                                            tracing::info!("IRC confirmed presence (ROOMSTATE) in #{ch}");
                                                            let _ = event_tx.send(IrcEvent::Joined(ch)).await;
                                                        }
                                                    }
                                                    ParsedIrc::SelfPart { user, channel } => {
                                                        if user.eq_ignore_ascii_case(&nick) {
                                                            in_flight_joins.remove(&channel);
                                                            if confirmed_joined.remove(&channel) {
                                                                if desired_set.contains(&channel) {
                                                                    tracing::warn!("Unexpected server-side PART received for #{channel}; queuing rejoin.");
                                                                    let _ = event_tx.send(IrcEvent::ServerParted(channel)).await;
                                                                } else {
                                                                    let _ = event_tx.send(IrcEvent::Parted(channel)).await;
                                                                }
                                                            }
                                                        }
                                                    }
                                                    ParsedIrc::Reconnect => {
                                                        tracing::info!("Twitch IRC requested RECONNECT");
                                                        disconnect_reason = "Server requested RECONNECT".to_string();
                                                        fast_reconnect = true;
                                                        should_reconnect = true;
                                                        break;
                                                    }
                                                    ParsedIrc::Event(IrcEvent::UserState { channel, is_subscribed }) => {
                                                        in_flight_joins.remove(&channel);
                                                        if desired_set.contains(&channel) && confirmed_joined.insert(channel.clone()) {
                                                            tracing::info!("IRC confirmed presence (USERSTATE) in #{channel}");
                                                            let _ = event_tx.send(IrcEvent::Joined(channel.clone())).await;
                                                        }
                                                        let _ = event_tx.send(IrcEvent::UserState { channel, is_subscribed }).await;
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
                                            disconnect_reason = "WebSocket Pong write error".to_string();
                                            break;
                                        }
                                    }
                                    Some(Ok(Message::Pong(_))) => {
                                        last_server_activity = Instant::now();
                                    }
                                    Some(Ok(Message::Close(frame_opt))) => {
                                        let detail = frame_opt
                                            .map(|c| format!("code={} reason={}", c.code, c.reason))
                                            .unwrap_or_else(|| "no close frame".to_string());
                                        disconnect_reason = format!("IRC WebSocket closed by server ({detail})");
                                        tracing::warn!("{disconnect_reason}");
                                        break;
                                    }
                                    None => {
                                        disconnect_reason = "IRC WebSocket stream ended (EOF)".to_string();
                                        tracing::warn!("{disconnect_reason}");
                                        break;
                                    }
                                    Some(Err(err)) => {
                                        disconnect_reason = format!("IRC WebSocket error: {err}");
                                        tracing::warn!("{disconnect_reason}");
                                        break;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }

                    let _ = event_tx
                        .send(IrcEvent::Disconnected(disconnect_reason))
                        .await;
                }
                Err(err) => {
                    tracing::warn!("IRC connection error: {err}");
                    let _ = event_tx
                        .send(IrcEvent::Disconnected(err.to_string()))
                        .await;
                }
            }

            if session.is_none() || desired_order.is_empty() || auth_blocked_token.is_some() {
                continue;
            }

            let delay_ms = if fast_reconnect {
                350
            } else {
                let base = 1500u64.saturating_mul(1u64 << backoff_attempt.min(5));
                backoff_attempt = backoff_attempt.saturating_add(1);
                let jitter: u64 = rand::thread_rng().gen_range(0..=800);
                (base + jitter).min(45_000)
            };

            tokio::select! {
                _ = sleep(Duration::from_millis(delay_ms)) => {}
                cmd = cmd_rx.recv() => {
                    match cmd {
                        Some(IrcCommand::UpdateSession(s)) => {
                            auth_blocked_token = None;
                            session = s;
                        }
                        Some(IrcCommand::SyncChannels(chs)) => {
                            let (ord, set) = normalize_channel_order(chs);
                            desired_order = ord;
                            desired_set = set;
                        }
                        Some(IrcCommand::RejoinChannel(_)) => {}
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

/// Builds the WebSocket upgrade request for `wss://irc-ws.chat.twitch.tv:443` with Twitch Web
/// `Origin` and `User-Agent` headers.
fn build_irc_ws_request(
    url: &str,
) -> Result<tokio_tungstenite::tungstenite::http::Request<()>, String> {
    let mut req = url
        .into_client_request()
        .map_err(|e| format!("Invalid IRC WebSocket URL: {e}"))?;
    req.headers_mut()
        .insert("Origin", HeaderValue::from_static("https://www.twitch.tv"));
    req.headers_mut()
        .insert("User-Agent", HeaderValue::from_static(DEFAULT_USER_AGENT));
    Ok(req)
}

/// Builds the exact ordered Twitch IRCv3 authentication handshake frames (`CAP REQ`, `PASS`, `NICK`, `USER`).
pub fn build_irc_handshake_frames(clean_token: &str, lowercase_nick: &str) -> [String; 4] {
    let nick = lowercase_nick.trim().to_lowercase();
    [
        "CAP REQ :twitch.tv/membership twitch.tv/tags twitch.tv/commands".to_string(),
        format!("PASS oauth:{clean_token}"),
        format!("NICK {nick}"),
        format!("USER {nick} 8 * :{nick}"),
    ]
}

#[derive(Debug)]
pub enum ParsedIrc {
    /// `:tmi.twitch.tv 001 <user> :Welcome, GLHF!`
    Welcome(String),
    /// `:tmi.twitch.tv NOTICE * :Login authentication failed`
    AuthFailed(String),
    /// `:tmi.twitch.tv 366 <user> #<channel> :End of /NAMES list`
    EndOfNames(String),
    /// `@emote-only=0;... :tmi.twitch.tv ROOMSTATE #<channel>`
    RoomState(String),
    /// `:tmi.twitch.tv PONG tmi.twitch.tv :tmi.twitch.tv` or `PONG :tmi.twitch.tv`
    Pong,
    /// `:<user>!<user>@<user>.tmi.twitch.tv PART #<channel>`
    SelfPart { user: String, channel: String },
    Reconnect,
    Event(IrcEvent),
}

/// Zero-allocation-friendly IRCv3 line parser for Twitch `001`, `366`, `PART`, `USERSTATE`,
/// `PRIVMSG`, `NOTICE`, and `RECONNECT` frames.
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
        "001" => {
            let user = params
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_lowercase();
            Some(ParsedIrc::Welcome(user))
        }
        "366" => {
            // Format: `<user> #<channel> :End of /NAMES list`
            let mut parts = params.split_whitespace();
            let _user = parts.next();
            let raw_ch = parts.next().unwrap_or_default();
            let ch = raw_ch.trim().trim_start_matches('#').to_lowercase();
            if ch.is_empty() {
                None
            } else {
                Some(ParsedIrc::EndOfNames(ch))
            }
        }
        "ROOMSTATE" => {
            let ch = params
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .trim()
                .trim_start_matches('#')
                .to_lowercase();
            if ch.is_empty() {
                None
            } else {
                Some(ParsedIrc::RoomState(ch))
            }
        }
        "PONG" => Some(ParsedIrc::Pong),
        "PART" => {
            let user = prefix
                .and_then(|p| p.split('!').next())
                .unwrap_or_default()
                .to_lowercase();
            let channel = params
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .trim()
                .trim_start_matches('#')
                .to_lowercase();
            if user.is_empty() || channel.is_empty() {
                None
            } else {
                Some(ParsedIrc::SelfPart { user, channel })
            }
        }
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
            let msg_lower = msg_part.to_ascii_lowercase();
            if channel.is_none()
                && (msg_lower.contains("login authentication failed")
                    || msg_lower.contains("login unsuccessful")
                    || msg_lower.contains("improperly formatted auth"))
            {
                return Some(ParsedIrc::AuthFailed(msg_part.to_string()));
            }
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
    fn sanitizes_repeated_oauth_prefixes_cleanly() {
        assert_eq!(sanitize_irc_oauth_token("oauth:abc123"), "abc123");
        assert_eq!(sanitize_irc_oauth_token("oauth:oauth:abc123"), "abc123");
        assert_eq!(sanitize_irc_oauth_token("  OAuth Bearer xyz789 "), "xyz789");
        assert_eq!(sanitize_irc_oauth_token("\"plain_tok\""), "plain_tok");
    }

    #[test]
    fn parses_welcome_366_end_of_names_and_auth_failed() {
        assert!(matches!(
            parse_irc_line(":tmi.twitch.tv 001 MyUser :Welcome, GLHF!"),
            Some(ParsedIrc::Welcome(ref u)) if u == "myuser"
        ));
        assert!(matches!(
            parse_irc_line(":tmi.twitch.tv 366 myuser #streamer_one :End of /NAMES list"),
            Some(ParsedIrc::EndOfNames(ref ch)) if ch == "streamer_one"
        ));
        assert!(matches!(
            parse_irc_line(":tmi.twitch.tv NOTICE * :Login authentication failed"),
            Some(ParsedIrc::AuthFailed(ref msg)) if msg.contains("Login authentication failed")
        ));
        assert!(matches!(
            parse_irc_line(":myuser!myuser@myuser.tmi.twitch.tv PART #streamer_one"),
            Some(ParsedIrc::SelfPart { ref user, ref channel }) if user == "myuser" && channel == "streamer_one"
        ));
    }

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

    #[test]
    fn parses_pong_roomstate_and_builds_complete_handshake() {
        assert!(matches!(
            parse_irc_line(":tmi.twitch.tv PONG tmi.twitch.tv :tmi.twitch.tv"),
            Some(ParsedIrc::Pong)
        ));
        assert!(matches!(
            parse_irc_line("PONG :tmi.twitch.tv"),
            Some(ParsedIrc::Pong)
        ));
        assert!(matches!(
            parse_irc_line("@emote-only=0;room-id=12345 :tmi.twitch.tv ROOMSTATE #MyChannel"),
            Some(ParsedIrc::RoomState(ref ch)) if ch == "mychannel"
        ));

        let frames = build_irc_handshake_frames("secret_tok", "NkmSonny");
        assert_eq!(
            frames[0],
            "CAP REQ :twitch.tv/membership twitch.tv/tags twitch.tv/commands"
        );
        assert_eq!(frames[1], "PASS oauth:secret_tok");
        assert_eq!(frames[2], "NICK nkmsonny");
        assert_eq!(frames[3], "USER nkmsonny 8 * :nkmsonny");
    }
}
