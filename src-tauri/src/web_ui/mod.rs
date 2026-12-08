use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use rand::Rng;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, RwLock};

use crate::i18n;
use crate::models::config::{ChannelConfig, SlotSelectionMode, WebUiConfig};
use crate::models::events::{LogAddedPayload, PausedChangedPayload, EVENT_LOG_ADDED, EVENT_PAUSED_CHANGED, EVENT_STATE_CHANGED};
use crate::models::state::{ChannelRuntimeState, LogCategory, LogEntry};
use crate::runtime::{emit_if_window_open, refresh_tray_state, RuntimeContext};
use crate::system::metrics::current_process_memory;

const WEB_UI_HTML: &str = include_str!("web_ui.html");
const MAX_HTTP_REQ_BYTES: usize = 65_536;
const SESSION_TTL: Duration = Duration::from_secs(24 * 3600);
const SESSION_COOKIE_NAME: &str = "tv_session";

/// CLI overrides parsed at process startup (`--help`, `--version`, `--headless`, `--web-ui`, `--web-port`, `--web-host` / `--web-bind`, `--web-password`, `--set-web-password`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOptions {
    pub help: bool,
    pub version: bool,
    pub headless: bool,
    pub autostart: bool,
    pub web_ui: bool,
    pub web_port: Option<u16>,
    pub web_bind: Option<String>,
    pub web_password: Option<String>,
    pub set_web_password: Option<String>,
}

impl CliOptions {
    pub fn from_iter<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut opts = Self::default();
        let mut iter = args.into_iter().peekable();
        while let Some(raw) = iter.next() {
            let arg = raw.as_ref();
            if arg == "-h" || arg == "--help" {
                opts.help = true;
            } else if arg == "-V" || arg == "--version" {
                opts.version = true;
            } else if arg == "--headless" {
                opts.headless = true;
            } else if arg == "--autostart" {
                opts.autostart = true;
            } else if arg == "--web-ui" {
                opts.web_ui = true;
            } else if arg == "--web-port" {
                if let Some(val) = iter.next() {
                    if let Ok(p) = val.as_ref().trim().parse::<u16>() {
                        if p > 0 {
                            opts.web_port = Some(p);
                        }
                    }
                }
            } else if let Some(val) = arg.strip_prefix("--web-port=") {
                if let Ok(p) = val.trim().parse::<u16>() {
                    if p > 0 {
                        opts.web_port = Some(p);
                    }
                }
            } else if arg == "--web-bind" || arg == "--web-host" {
                if let Some(val) = iter.next() {
                    let trimmed = val.as_ref().trim();
                    if !trimmed.is_empty() {
                        opts.web_bind = Some(trimmed.to_string());
                    }
                }
            } else if let Some(val) = arg
                .strip_prefix("--web-bind=")
                .or_else(|| arg.strip_prefix("--web-host="))
            {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    opts.web_bind = Some(trimmed.to_string());
                }
            } else if arg == "--web-password" {
                if let Some(val) = iter.next() {
                    let trimmed = val.as_ref().trim();
                    if !trimmed.is_empty() {
                        opts.web_password = Some(trimmed.to_string());
                    }
                }
            } else if let Some(val) = arg.strip_prefix("--web-password=") {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    opts.web_password = Some(trimmed.to_string());
                }
            } else if arg == "--set-web-password" {
                if let Some(val) = iter.next() {
                    opts.set_web_password = Some(val.as_ref().trim().to_string());
                }
            } else if let Some(val) = arg.strip_prefix("--set-web-password=") {
                opts.set_web_password = Some(val.trim().to_string());
            }
        }
        opts
    }

    pub fn from_env() -> Self {
        let mut opts = Self::from_iter(std::env::args().skip(1));
        if opts.web_password.is_none() {
            if let Ok(env_pw) = std::env::var("TWITCHVIEWER_WEB_PASSWORD") {
                let trimmed = env_pw.trim();
                if !trimmed.is_empty() {
                    opts.web_password = Some(trimmed.to_string());
                }
            }
        }
        opts
    }
}

/// Runtime controller stored inside `AppState` to start, restart, or stop the Web UI HTTP server cleanly.
pub struct WebUiServerHandle {
    pub shutdown_tx: watch::Sender<bool>,
    pub bind_addr: String,
    pub password: Arc<RwLock<String>>,
}

/// Generates a random 16-character alphanumeric password for the opt-in Web UI.
pub fn generate_web_ui_password() -> String {
    const CHARSET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789";
    let mut rng = rand::thread_rng();
    (0..16)
        .map(|_| CHARSET[rng.gen_range(0..CHARSET.len())] as char)
        .collect()
}

fn generate_session_token() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill(&mut bytes);
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Constant-time byte comparison to prevent timing attacks on password/token checks.
pub fn ct_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Resolves effective `(enabled, bind_ip, port, password)` combining persisted config & CLI overrides.
pub fn resolve_effective_web_ui(cfg: &WebUiConfig, cli: &CliOptions) -> (bool, String, u16, String) {
    let enabled = cfg.web_ui_enabled || cli.web_ui;
    let bind = cli
        .web_bind
        .clone()
        .unwrap_or_else(|| {
            let trimmed = cfg.web_ui_bind.trim();
            if trimmed.is_empty() {
                "127.0.0.1".to_string()
            } else {
                trimmed.to_string()
            }
        });
    let port = cli
        .web_port
        .unwrap_or(if cfg.web_ui_port == 0 { 8787 } else { cfg.web_ui_port });
    let password = cli
        .web_password
        .clone()
        .filter(|p| !p.trim().is_empty())
        .unwrap_or_else(|| cfg.web_ui_password.clone());
    (enabled, bind, port, password)
}

/// Stops the embedded HTTP Web UI server if currently running (used on headless shutdown).
pub async fn stop_web_ui_server(app: &RuntimeContext) {
    let state = app.state();
    if let Some(handle) = state.web_ui_server.write().await.take() {
        let _ = handle.shutdown_tx.send(true);
    }
}

/// Starts, restarts, or stops the optional HTTP Web UI server based on current config + CLI flags.
/// Strictly guarantees **no port is bound** while disabled.
pub async fn sync_web_ui_server(app: &RuntimeContext) {
    let state = app.state();
    let cli = state.cli_options.clone();
    let mut web_cfg = state.config.read().await.web_ui.clone();
    let (enabled, bind, port, mut password) = resolve_effective_web_ui(&web_cfg, &cli);

    if !enabled {
        let prev = state.web_ui_server.write().await.take();
        if let Some(handle) = prev {
            let _ = handle.shutdown_tx.send(true);
            let lang = state.lang();
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::System,
                channel_login: None,
                message: i18n::log_web_ui_stopped(lang),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            if state.push_log(entry.clone()).await {
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
        }
        return;
    }

    // If `--web-password` / `TWITCHVIEWER_WEB_PASSWORD` was supplied, persist it if different;
    // otherwise auto-generate a random 16-character password on first enable if empty.
    let config_path = state
        .storage
        .base_dir()
        .join(crate::storage::json_store::CONFIG_FILE);
    let mut freshly_generated = false;
    if password.trim().is_empty() {
        password = generate_web_ui_password();
        freshly_generated = true;
    }
    if web_cfg.web_ui_password != password {
        web_cfg.web_ui_password = password.clone();
        let mut cfg = state.config.write().await;
        cfg.web_ui.web_ui_password = password.clone();
        let _ = state.storage.save_config(&cfg);
    }

    let addr = format!("{bind}:{port}");
    {
        let cur = state.web_ui_server.read().await;
        if let Some(ref existing) = *cur {
            if existing.bind_addr == addr {
                let mut cur_pw = existing.password.write().await;
                if ct_eq(cur_pw.as_str(), &password) {
                    return;
                }
                // Update password in-place without dropping the listener
                *cur_pw = password.clone();
                return;
            }
        }
    }

    // Stop any previous listener before rebinding
    if let Some(prev) = state.web_ui_server.write().await.take() {
        let _ = prev.shutdown_tx.send(true);
        tokio::time::sleep(Duration::from_millis(80)).await;
    }

    let lang = state.lang();
    let listener = match TcpListener::bind(&addr).await {
        Ok(l) => l,
        Err(err) => {
            tracing::error!("[Web UI] Failed to bind {addr}: {err}");
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::Error,
                channel_login: None,
                message: i18n::log_web_ui_bind_error(lang, &addr, &err.to_string()),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            if state.push_log(entry.clone()).await {
                emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
            return;
        }
    };

    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let password_arc = Arc::new(RwLock::new(password.clone()));
    *state.web_ui_server.write().await = Some(WebUiServerHandle {
        shutdown_tx,
        bind_addr: addr.clone(),
        password: password_arc.clone(),
    });

    let display_url = format!("http://{addr}");
    if freshly_generated && app.is_headless() {
        let gen_msg = i18n::log_web_ui_password_generated(
            lang,
            &password,
            &config_path.to_string_lossy(),
        );
        tracing::info!("{gen_msg}");
    }
    tracing::info!(
        "[Web UI] Listening on {display_url} (password-protected; password stored in {})",
        config_path.display()
    );
    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category: LogCategory::System,
        channel_login: None,
        message: i18n::log_web_ui_started(lang, &display_url),
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
    };
    if state.push_log(entry.clone()).await {
        emit_if_window_open(app, EVENT_LOG_ADDED, LogAddedPayload { entry });
    }

    let app_clone = app.clone();
    let sessions: Arc<RwLock<HashMap<String, Instant>>> = Arc::new(RwLock::new(HashMap::new()));

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = shutdown_rx.changed() => {
                    if *shutdown_rx.borrow() {
                        break;
                    }
                }
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, _peer)) => {
                            let app_req = app_clone.clone();
                            let sess_req = sessions.clone();
                            let pw_req = password_arc.clone();
                            tokio::spawn(async move {
                                let _ = handle_connection(stream, app_req, sess_req, pw_req).await;
                            });
                        }
                        Err(err) => {
                            tracing::debug!("[Web UI] Accept error: {err}");
                            tokio::time::sleep(Duration::from_millis(50)).await;
                        }
                    }
                }
            }
        }
    });
}

#[derive(Debug)]
struct ParsedHttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn parse_http_request(raw: &[u8]) -> Option<ParsedHttpRequest> {
    let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head_str = std::str::from_utf8(&raw[..header_end]).ok()?;
    let mut lines = head_str.split("\r\n");
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_ascii_uppercase();
    let full_target = parts.next()?;
    let path = full_target
        .split('?')
        .next()
        .unwrap_or("/")
        .to_string();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
        }
    }

    let body = raw[(header_end + 4)..].to_vec();
    Some(ParsedHttpRequest {
        method,
        path,
        headers,
        body,
    })
}

fn extract_session_token(headers: &HashMap<String, String>) -> Option<String> {
    if let Some(auth) = headers.get("authorization") {
        if let Some(tok) = auth
            .strip_prefix("Bearer ")
            .or_else(|| auth.strip_prefix("bearer "))
        {
            let clean = tok.trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    if let Some(cookie_hdr) = headers.get("cookie") {
        for part in cookie_hdr.split(';') {
            if let Some((k, v)) = part.trim().split_once('=') {
                if k.trim() == SESSION_COOKIE_NAME {
                    let clean = v.trim();
                    if !clean.is_empty() {
                        return Some(clean.to_string());
                    }
                }
            }
        }
    }
    None
}

async fn is_authenticated(
    headers: &HashMap<String, String>,
    sessions: &Arc<RwLock<HashMap<String, Instant>>>,
) -> bool {
    let Some(token) = extract_session_token(headers) else {
        return false;
    };
    let mut map = sessions.write().await;
    map.retain(|_, created| created.elapsed() < SESSION_TTL);
    if let Some(ts) = map.get_mut(&token) {
        *ts = Instant::now();
        true
    } else {
        false
    }
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    extra_headers: &[(&str, String)],
    body: &[u8],
) -> std::io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await
}

async fn write_json(
    stream: &mut TcpStream,
    status: &str,
    extra_headers: &[(&str, String)],
    val: &Value,
) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    write_response(
        stream,
        status,
        "application/json; charset=utf-8",
        extra_headers,
        &bytes,
    )
    .await
}

async fn handle_connection(
    mut stream: TcpStream,
    app: RuntimeContext,
    sessions: Arc<RwLock<HashMap<String, Instant>>>,
    expected_password: Arc<RwLock<String>>,
) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 2048];
    let mut expected_total: Option<usize> = None;

    let read_res = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > MAX_HTTP_REQ_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "request too large",
                ));
            }
            if expected_total.is_none() {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = std::str::from_utf8(&buf[..pos]).unwrap_or("");
                    let content_len = head
                        .split("\r\n")
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                v.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    expected_total = Some(pos + 4 + content_len);
                }
            }
            if let Some(tot) = expected_total {
                if buf.len() >= tot {
                    break;
                }
            }
        }
        Ok::<(), std::io::Error>(())
    })
    .await;

    if read_res.is_err() || matches!(read_res, Ok(Err(_))) {
        return write_json(
            &mut stream,
            "400 Bad Request",
            &[],
            &json!({ "error": "Invalid HTTP request" }),
        )
        .await;
    }

    let Some(req) = parse_http_request(&buf) else {
        return write_json(
            &mut stream,
            "400 Bad Request",
            &[],
            &json!({ "error": "Malformed HTTP request" }),
        )
        .await;
    };

    // 1. Public routes: HTML shell, auth status, login, logout
    if req.method == "GET" && (req.path == "/" || req.path == "/index.html") {
        return write_response(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            &[],
            WEB_UI_HTML.as_bytes(),
        )
        .await;
    }

    let state = app.state();
    let lang_str = match state.lang() {
        crate::i18n::Lang::Fr => "fr",
        crate::i18n::Lang::En => "en",
    };

    if req.method == "GET" && req.path == "/api/auth/status" {
        let authed = is_authenticated(&req.headers, &sessions).await;
        return write_json(
            &mut stream,
            "200 OK",
            &[],
            &json!({ "authenticated": authed, "language": lang_str }),
        )
        .await;
    }

    if req.method == "POST" && req.path == "/api/login" {
        #[derive(Deserialize)]
        struct LoginBody {
            password: String,
        }
        let Ok(body) = serde_json::from_slice::<LoginBody>(&req.body) else {
            return write_json(
                &mut stream,
                "400 Bad Request",
                &[],
                &json!({ "error": "Invalid login payload" }),
            )
            .await;
        };
        let expected_now = expected_password.read().await.clone();
        if !ct_eq(body.password.trim(), expected_now.as_str()) {
            return write_json(
                &mut stream,
                "401 Unauthorized",
                &[],
                &json!({ "error": "Invalid password" }),
            )
            .await;
        }
        let token = generate_session_token();
        {
            let mut map = sessions.write().await;
            map.retain(|_, ts| ts.elapsed() < SESSION_TTL);
            if map.len() >= 64 {
                map.clear();
            }
            map.insert(token.clone(), Instant::now());
        }
        let cookie = format!(
            "{SESSION_COOKIE_NAME}={token}; HttpOnly; SameSite=Strict; Path=/; Max-Age=86400"
        );
        return write_json(
            &mut stream,
            "200 OK",
            &[("Set-Cookie", cookie)],
            &json!({ "ok": true, "token": token, "language": lang_str }),
        )
        .await;
    }

    if req.method == "POST" && req.path == "/api/logout" {
        if let Some(tok) = extract_session_token(&req.headers) {
            sessions.write().await.remove(&tok);
        }
        let clear = format!("{SESSION_COOKIE_NAME}=; HttpOnly; SameSite=Strict; Path=/; Max-Age=0");
        return write_json(
            &mut stream,
            "200 OK",
            &[("Set-Cookie", clear)],
            &json!({ "ok": true }),
        )
        .await;
    }

    // 2. All remaining /api/* endpoints require valid session authentication
    if !is_authenticated(&req.headers, &sessions).await {
        return write_json(
            &mut stream,
            "401 Unauthorized",
            &[],
            &json!({ "error": "Unauthorized" }),
        )
        .await;
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/api/auth/password") => {
            #[derive(Deserialize)]
            struct ChangePwBody {
                current_password: String,
                new_password: String,
            }
            let Ok(body) = serde_json::from_slice::<ChangePwBody>(&req.body) else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": "Invalid password payload" }),
                )
                .await;
            };
            let lang = state.lang();
            let current_expected = expected_password.read().await.clone();
            if !ct_eq(body.current_password.trim(), current_expected.as_str()) {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": i18n::err_web_password_wrong_current(lang) }),
                )
                .await;
            }
            let new_pw = body.new_password.trim().to_string();
            if new_pw.chars().count() < 4 {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": i18n::err_web_password_too_short(lang) }),
                )
                .await;
            }
            {
                let mut cfg = state.config.write().await;
                cfg.web_ui.web_ui_password = new_pw.clone();
                if let Err(err) = state.storage.save_config(&cfg) {
                    return write_json(
                        &mut stream,
                        "500 Internal Server Error",
                        &[],
                        &json!({ "error": err.to_string() }),
                    )
                    .await;
                }
            }
            *expected_password.write().await = new_pw;
            if let Some(caller_tok) = extract_session_token(&req.headers) {
                let mut map = sessions.write().await;
                map.retain(|k, _| ct_eq(k, &caller_tok));
            }
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::System,
                channel_login: None,
                message: i18n::log_web_ui_password_changed(lang),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            if state.push_log(entry.clone()).await {
                emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            }
            emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
            write_json(&mut stream, "200 OK", &[], &json!({ "ok": true })).await
        }
        ("GET", "/api/overview") => {
            let auth = state.auth.read().await.clone();
            let paused = state.paused.load(std::sync::atomic::Ordering::Relaxed);
            let hermes = state
                .hermes_connected
                .load(std::sync::atomic::Ordering::Relaxed);
            let irc = state
                .irc_connected
                .load(std::sync::atomic::Ordering::Relaxed);
            let slot_1 = state.slot_1.read().await.clone();
            let slot_2 = state.slot_2.read().await.clone();
            let selected_drops_channel = state.selected_drops_channel.read().await.clone();
            let drops_auto_farm = state.auto_farm.read().await.clone();
            let stats = state.stats.read().await.clone();
            let memory = current_process_memory();
            write_json(
                &mut stream,
                "200 OK",
                &[],
                &json!({
                    "auth": auth,
                    "paused": paused,
                    "resolved_language": lang_str,
                    "hermes_connected": hermes,
                    "irc_connected": irc,
                    "slot_1": slot_1,
                    "slot_2": slot_2,
                    "selected_drops_channel": selected_drops_channel,
                    "drops_auto_farm": drops_auto_farm,
                    "stats": stats,
                    "memory": memory,
                    "debug_mode": state.is_debug_mode()
                }),
            )
            .await
        }
        ("POST", "/api/pause") => {
            #[derive(Deserialize)]
            struct PauseBody {
                paused: bool,
            }
            let Ok(body) = serde_json::from_slice::<PauseBody>(&req.body) else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": "Invalid payload" }),
                )
                .await;
            };
            let lang = state.lang();
            state
                .paused
                .store(body.paused, std::sync::atomic::Ordering::Relaxed);
            let watching = if body.paused {
                0
            } else {
                state.watching_count().await
            };
            let chats = if body.paused {
                0
            } else {
                state.irc_joined_count().await
            };
            let _ = refresh_tray_state(&app, lang, body.paused, watching, chats);
            let entry = LogEntry {
                id: uuid::Uuid::new_v4().to_string(),
                timestamp: Utc::now(),
                category: LogCategory::System,
                channel_login: None,
                message: i18n::log_paused_from_ui(lang, body.paused),
                giveaway_command: None,
                giveaway_auto_sent: None,
                is_debug: false,
            };
            state.push_log(entry.clone()).await;
            state.engine_notify.notify_one();
            emit_if_window_open(
                &app,
                EVENT_PAUSED_CHANGED,
                PausedChangedPayload {
                    paused: body.paused,
                },
            );
            emit_if_window_open(&app, EVENT_LOG_ADDED, LogAddedPayload { entry });
            write_json(&mut stream, "200 OK", &[], &json!({ "paused": body.paused })).await
        }
        ("GET", "/api/drops") => {
            let drops = state.drops.read().await.clone();
            let active_campaigns = state.active_campaigns.read().await.clone();
            let drops_auto_farm = state.auto_farm.read().await.clone();
            let slot_1 = state.slot_1.read().await.clone();
            let slot_2 = state.slot_2.read().await.clone();
            write_json(
                &mut stream,
                "200 OK",
                &[],
                &json!({
                    "drops": drops,
                    "active_campaigns": active_campaigns,
                    "drops_auto_farm": drops_auto_farm,
                    "slot_1": slot_1,
                    "slot_2": slot_2
                }),
            )
            .await
        }
        ("POST", "/api/drops/farm") => {
            #[derive(Deserialize)]
            struct FarmBody {
                campaign_id: String,
            }
            let Ok(body) = serde_json::from_slice::<FarmBody>(&req.body) else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": "Missing campaign_id" }),
                )
                .await;
            };
            match crate::engine::start_campaign_auto_farm_internal(&app, &body.campaign_id).await {
                Ok(af) => write_json(&mut stream, "200 OK", &[], &json!(af)).await,
                Err(err) => {
                    write_json(
                        &mut stream,
                        "400 Bad Request",
                        &[],
                        &json!({ "error": err.to_string() }),
                    )
                    .await
                }
            }
        }
        ("POST", "/api/drops/stop") => {
            let _ = crate::engine::stop_campaign_auto_farm_internal(&app, false).await;
            write_json(&mut stream, "200 OK", &[], &json!({ "ok": true })).await
        }
        ("POST", "/api/drops/refresh") => {
            let Some(session) = state.session.read().await.clone() else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": i18n::err_not_signed_in(state.lang()) }),
                )
                .await;
            };
            let n = crate::engine::refresh_drops_and_autoclaim_with_force(&app, &session, true).await;
            write_json(&mut stream, "200 OK", &[], &json!({ "count": n })).await
        }
        ("GET", "/api/channels") => {
            let (channels, watching) = {
                let cfg = state.config.read().await;
                (cfg.channels.clone(), cfg.watching.clone())
            };
            let channels_runtime = state.channels_runtime.read().await.clone();
            let slot_1 = state.slot_1.read().await.clone();
            let slot_2 = state.slot_2.read().await.clone();
            let selected_drops_channel = state.selected_drops_channel.read().await.clone();
            let drops_auto_farm = state.auto_farm.read().await.clone();
            let recent_giveaways = state.stats.read().await.recent_giveaways.clone();
            write_json(
                &mut stream,
                "200 OK",
                &[],
                &json!({
                    "channels": channels,
                    "channels_runtime": channels_runtime,
                    "slot_1": slot_1,
                    "slot_2": slot_2,
                    "slot_selection_mode": watching.slot_selection_mode,
                    "max_active_watching_slots": watching.max_active_watching_slots,
                    "manual_slot_1": watching.manual_slot_1,
                    "manual_slot_2": watching.manual_slot_2,
                    "selected_drops_channel": selected_drops_channel,
                    "drops_auto_farm": drops_auto_farm,
                    "recent_giveaways": recent_giveaways
                }),
            )
            .await
        }
        ("POST", "/api/slots/mode") => {
            #[derive(Deserialize)]
            struct ModeBody {
                mode: SlotSelectionMode,
            }
            let Ok(body) = serde_json::from_slice::<ModeBody>(&req.body) else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": "Invalid slot mode" }),
                )
                .await;
            };
            let cur_s1 = state.slot_1.read().await.clone();
            let cur_s2 = state.slot_2.read().await.clone();
            {
                let mut cfg = state.config.write().await;
                if body.mode == SlotSelectionMode::Manual
                    && cfg.watching.slot_selection_mode != SlotSelectionMode::Manual
                {
                    if cfg.watching.manual_slot_1.is_none() {
                        cfg.watching.manual_slot_1 = cur_s1;
                    }
                    if cfg.watching.manual_slot_2.is_none() {
                        cfg.watching.manual_slot_2 = cur_s2;
                    }
                }
                cfg.watching.slot_selection_mode = body.mode;
                let _ = state.storage.save_config(&cfg);
            }
            crate::engine::sync_all_sockets_and_slots(&app).await;
            emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
            write_json(&mut stream, "200 OK", &[], &json!({ "mode": body.mode })).await
        }
        ("POST", "/api/slots/assign") => {
            #[derive(Deserialize)]
            struct AssignSlotBody {
                slot: u8,
                channel_login: Option<String>,
            }
            let Ok(body) = serde_json::from_slice::<AssignSlotBody>(&req.body) else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": "Missing slot" }),
                )
                .await;
            };
            let lang = state.lang();
            if body.slot != 1 && body.slot != 2 {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": i18n::err_invalid_slot(lang) }),
                )
                .await;
            }
            let normalized = body
                .channel_login
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty());
            let cur_s1 = state.slot_1.read().await.clone();
            let cur_s2 = state.slot_2.read().await.clone();
            let err_msg: Option<String> = {
                let mut cfg = state.config.write().await;
                if cfg.watching.slot_selection_mode == SlotSelectionMode::Auto {
                    cfg.watching.slot_selection_mode = SlotSelectionMode::Manual;
                    cfg.watching.manual_slot_1 = cur_s1;
                    cfg.watching.manual_slot_2 = cur_s2;
                }
                if let Some(ref target_login) = normalized {
                    if let Some(ch) = cfg
                        .channels
                        .iter_mut()
                        .find(|c| c.login.eq_ignore_ascii_case(target_login))
                    {
                        if !ch.is_enabled() {
                            ch.enabled = true;
                            ch.legacy_mode = None;
                        }
                        let exact = ch.login.to_lowercase();
                        if body.slot == 1 {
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
                        let _ = state.storage.save_config(&cfg);
                        None
                    } else {
                        Some(i18n::err_channel_not_found(lang))
                    }
                } else {
                    if body.slot == 1 {
                        cfg.watching.manual_slot_1 = None;
                    } else {
                        cfg.watching.manual_slot_2 = None;
                    }
                    let _ = state.storage.save_config(&cfg);
                    None
                }
            };
            if let Some(err) = err_msg {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": err }),
                )
                .await;
            }
            crate::engine::sync_all_sockets_and_slots(&app).await;
            emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
            write_json(&mut stream, "200 OK", &[], &json!({ "ok": true })).await
        }
        ("POST", "/api/channels/add") => {
            #[derive(Deserialize)]
            struct AddChBody {
                login: String,
            }
            let Ok(body) = serde_json::from_slice::<AddChBody>(&req.body) else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": "Missing login" }),
                )
                .await;
            };
            let lang = state.lang();
            let clean = body.login.trim().trim_start_matches('@').to_lowercase();
            let Some(session) = state.session.read().await.clone() else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": i18n::err_not_signed_in(lang) }),
                )
                .await;
            };
            match state.gql.fetch_user_by_login(&session, &clean).await {
                Ok(profile) => {
                    let mut cfg = state.config.write().await;
                    if cfg
                        .channels
                        .iter()
                        .any(|c| c.channel_id == profile.id || c.login.eq_ignore_ascii_case(&profile.login))
                    {
                        return write_json(
                            &mut stream,
                            "400 Bad Request",
                            &[],
                            &json!({ "error": i18n::err_channel_already_exists(lang, &profile.display_name) }),
                        )
                        .await;
                    }
                    let next_prio = cfg.channels.len();
                    let ch = ChannelConfig {
                        login: profile.login.clone(),
                        channel_id: profile.id.clone(),
                        display_name: profile.display_name.clone(),
                        avatar_url: profile.avatar_url.clone(),
                        priority: next_prio,
                        enabled: true,
                        legacy_mode: None,
                        giveaway_monitor: true,
                        giveaway_auto_send: None,
                        watch_goal: None,
                    };
                    cfg.channels.push(ch.clone());
                    let _ = state.storage.save_config(&cfg);
                    drop(cfg);

                    state.channels_runtime.write().await.insert(
                        profile.id.clone(),
                        ChannelRuntimeState {
                            channel_id: profile.id.clone(),
                            login: profile.login.clone(),
                            ..Default::default()
                        },
                    );
                    let app_sync = app.clone();
                    let sess_sync = session.clone();
                    let login_sync = profile.login.clone();
                    tokio::spawn(async move {
                        let st = app_sync.state();
                        if let Ok(snaps) = st
                            .gql
                            .fetch_channels_batch(&sess_sync, &[login_sync])
                            .await
                        {
                            if let Some(snap) = snaps.into_iter().next() {
                                let now = Utc::now();
                                st.channels_runtime.write().await.insert(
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
                            }
                        }
                        crate::engine::sync_all_sockets_and_slots(&app_sync).await;
                    });
                    emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
                    write_json(&mut stream, "200 OK", &[], &json!(ch)).await
                }
                Err(err) => {
                    write_json(
                        &mut stream,
                        "400 Bad Request",
                        &[],
                        &json!({ "error": err.to_string() }),
                    )
                    .await
                }
            }
        }
        ("POST", "/api/channels/remove") => {
            #[derive(Deserialize)]
            struct RmChBody {
                channel_id: String,
            }
            let Ok(body) = serde_json::from_slice::<RmChBody>(&req.body) else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": "Missing channel_id" }),
                )
                .await;
            };
            {
                let mut cfg = state.config.write().await;
                cfg.channels.retain(|c| c.channel_id != body.channel_id);
                for (i, ch) in cfg.channels.iter_mut().enumerate() {
                    ch.priority = i;
                }
                let _ = state.storage.save_config(&cfg);
            }
            state.channels_runtime.write().await.remove(&body.channel_id);
            crate::engine::sync_all_sockets_and_slots(&app).await;
            write_json(&mut stream, "200 OK", &[], &json!({ "ok": true })).await
        }
        ("POST", "/api/channels/drops-focus") => {
            #[derive(Deserialize)]
            struct FocusBody {
                channel_login: String,
            }
            let Ok(body) = serde_json::from_slice::<FocusBody>(&req.body) else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": "Missing channel_login" }),
                )
                .await;
            };
            let wanted = body.channel_login.trim().to_lowercase();
            let s1 = state.slot_1.read().await.clone();
            let s2 = state.slot_2.read().await.clone();
            let in_slot = s1.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(&wanted))
                || s2.as_deref().is_some_and(|l| l.eq_ignore_ascii_case(&wanted));
            if !in_slot {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": i18n::err_drops_channel_not_in_slot(state.lang(), &wanted) }),
                )
                .await;
            }
            *state.selected_drops_channel.write().await = Some(wanted.clone());
            *state.drops_conflict.write().await = false;
            emit_if_window_open(&app, EVENT_STATE_CHANGED, ());
            write_json(&mut stream, "200 OK", &[], &json!({ "selected": wanted })).await
        }
        ("GET", "/api/logs") => {
            let logs: Vec<LogEntry> = state.logs.read().await.iter().cloned().collect();
            write_json(
                &mut stream,
                "200 OK",
                &[],
                &json!({
                    "logs": logs,
                    "debug_mode": state.is_debug_mode()
                }),
            )
            .await
        }
        _ => {
            write_json(
                &mut stream,
                "404 Not Found",
                &[],
                &json!({ "error": "Not found" }),
            )
            .await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags_for_headless_and_web_ui() {
        let opts = CliOptions::from_iter([
            "--headless",
            "--web-ui",
            "--web-port",
            "9090",
            "--web-bind=0.0.0.0",
        ]);
        assert!(opts.headless);
        assert!(opts.web_ui);
        assert!(!opts.help);
        assert!(!opts.version);
        assert_eq!(opts.web_port, Some(9090));
        assert_eq!(opts.web_bind.as_deref(), Some("0.0.0.0"));

        let host_opts = CliOptions::from_iter([
            "--headless",
            "--web-ui",
            "--web-host",
            "0.0.0.0",
            "--web-port=8787",
        ]);
        assert!(host_opts.headless);
        assert!(host_opts.web_ui);
        assert_eq!(host_opts.web_bind.as_deref(), Some("0.0.0.0"));
        assert_eq!(host_opts.web_port, Some(8787));

        assert!(CliOptions::from_iter(["--help"]).help);
        assert!(CliOptions::from_iter(["-h"]).help);
        assert!(CliOptions::from_iter(["--version"]).version);
        assert!(CliOptions::from_iter(["-V"]).version);

        let pw_opts = CliOptions::from_iter([
            "--headless",
            "--web-ui",
            "--web-password",
            "MyCustomPass99",
        ]);
        assert_eq!(pw_opts.web_password.as_deref(), Some("MyCustomPass99"));

        let set_pw_opts = CliOptions::from_iter(["--set-web-password=AnotherPass42"]);
        assert_eq!(
            set_pw_opts.set_web_password.as_deref(),
            Some("AnotherPass42")
        );

        let default_opts = CliOptions::from_iter::<[&str; 0], _>([]);
        let (enabled, bind, port, _) =
            resolve_effective_web_ui(&WebUiConfig::default(), &default_opts);
        assert!(!enabled);
        assert_eq!(bind, "127.0.0.1");
        assert_eq!(port, 8787);
    }

    #[test]
    fn generates_random_16_char_password_and_checks_ct_eq() {
        let p1 = generate_web_ui_password();
        let p2 = generate_web_ui_password();
        assert_eq!(p1.len(), 16);
        assert_ne!(p1, p2);
        assert!(ct_eq(&p1, &p1));
        assert!(!ct_eq(&p1, &p2));
        assert!(!ct_eq("short", "longer"));
    }

    #[test]
    fn extracts_session_token_from_bearer_and_cookie() {
        let mut h1 = HashMap::new();
        h1.insert("authorization".to_string(), "Bearer abc123".to_string());
        assert_eq!(extract_session_token(&h1).as_deref(), Some("abc123"));

        let mut h2 = HashMap::new();
        h2.insert(
            "cookie".to_string(),
            "other=1; tv_session=tok999; foo=bar".to_string(),
        );
        assert_eq!(extract_session_token(&h2).as_deref(), Some("tok999"));
    }
}
