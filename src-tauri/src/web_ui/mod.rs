pub mod invoke;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use rand::Rng;
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{watch, RwLock};

use crate::i18n;
use crate::models::config::WebUiConfig;
use crate::models::events::{LogAddedPayload, EVENT_LOG_ADDED, EVENT_STATE_CHANGED};
use crate::models::state::{LogCategory, LogEntry};
use crate::runtime::{emit_if_window_open, RuntimeContext};

/// Full compiled Svelte 5 frontend (`../dist` produced by `npm run build`), embedded directly
/// inside the single binary so `--web-ui` delivers 100% desktop feature parity with zero external files.
#[derive(RustEmbed)]
#[folder = "../dist"]
struct FrontendAssets;

const MAX_HTTP_REQ_BYTES: usize = 2 * 1024 * 1024;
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
    let bind = cli.web_bind.clone().unwrap_or_else(|| {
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
pub fn sync_web_ui_server<'a>(
    app: &'a RuntimeContext,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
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
                *cur_pw = password.clone();
                return;
            }
        }
    }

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
        "[Web UI] Full dashboard listening on {display_url} (password-protected; password stored in {})",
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
                            let shut_req = shutdown_rx.clone();
                            tokio::spawn(async move {
                                let _ = handle_connection(stream, app_req, sess_req, pw_req, shut_req).await;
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
    })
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
    let path = full_target.split('?').next().unwrap_or("/").to_string();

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
    let guard = sessions.read().await;
    guard
        .iter()
        .any(|(k, created)| ct_eq(k, &token) && created.elapsed() < SESSION_TTL)
}

fn content_type_for_path(path: &str) -> &'static str {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".html") {
        "text/html; charset=utf-8"
    } else if lower.ends_with(".js") || lower.ends_with(".mjs") {
        "application/javascript; charset=utf-8"
    } else if lower.ends_with(".css") {
        "text/css; charset=utf-8"
    } else if lower.ends_with(".svg") {
        "image/svg+xml"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else if lower.ends_with(".ico") {
        "image/x-icon"
    } else if lower.ends_with(".json") {
        "application/json; charset=utf-8"
    } else if lower.ends_with(".woff2") {
        "font/woff2"
    } else if lower.ends_with(".woff") {
        "font/woff"
    } else {
        "application/octet-stream"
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
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nX-Content-Type-Options: nosniff\r\n",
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
    let mut headers: Vec<(&str, String)> = vec![("Cache-Control", "no-store".to_string())];
    headers.extend(extra_headers.iter().cloned());
    let bytes = serde_json::to_vec(val).unwrap_or_else(|_| b"{}".to_vec());
    write_response(stream, status, "application/json; charset=utf-8", &headers, &bytes).await
}

async fn serve_embedded_asset(stream: &mut TcpStream, req_path: &str) -> std::io::Result<()> {
    let clean = req_path.trim_start_matches('/');
    // Guard against path traversal
    if clean.contains("..") {
        return write_response(
            stream,
            "400 Bad Request",
            "text/plain; charset=utf-8",
            &[],
            b"Invalid path",
        )
        .await;
    }

    let lookup = if clean.is_empty() { "index.html" } else { clean };
    if let Some(asset) = FrontendAssets::get(lookup) {
        let ct = content_type_for_path(lookup);
        let cache = if lookup.starts_with("assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        return write_response(
            stream,
            "200 OK",
            ct,
            &[("Cache-Control", cache.to_string())],
            asset.data.as_ref(),
        )
        .await;
    }

    // SPA fallback to index.html for client-side routes (non-/api, non-asset paths)
    if !clean.starts_with("api/") && !clean.contains('.') {
        if let Some(index) = FrontendAssets::get("index.html") {
            return write_response(
                stream,
                "200 OK",
                "text/html; charset=utf-8",
                &[("Cache-Control", "no-cache".to_string())],
                index.data.as_ref(),
            )
            .await;
        }
    }

    write_response(
        stream,
        "404 Not Found",
        "text/plain; charset=utf-8",
        &[],
        b"Not Found",
    )
    .await
}

async fn serve_sse_events(
    mut stream: TcpStream,
    app: RuntimeContext,
    mut shutdown_rx: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nX-Accel-Buffering: no\r\n\r\n: connected\n\n";
    stream.write_all(head.as_bytes()).await?;
    stream.flush().await?;

    let mut rx = app.state().web_events_tx.subscribe();
    let mut ping = tokio::time::interval(Duration::from_secs(20));
    ping.tick().await;

    loop {
        tokio::select! {
            _ = shutdown_rx.changed() => {
                if *shutdown_rx.borrow() {
                    break;
                }
            }
            _ = ping.tick() => {
                if stream.write_all(b": ping\n\n").await.is_err() || stream.flush().await.is_err() {
                    break;
                }
            }
            ev_res = rx.recv() => {
                match ev_res {
                    Ok(ev) => {
                        if let Ok(json_line) = serde_json::to_string(&ev) {
                            let frame = format!("data: {json_line}\n\n");
                            if stream.write_all(frame.as_bytes()).await.is_err()
                                || stream.flush().await.is_err()
                            {
                                break;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        // Ask client to refresh snapshot after any burst lag
                        let frame = "data: {\"event\":\"tv://state-changed\",\"payload\":null}\n\n";
                        if stream.write_all(frame.as_bytes()).await.is_err()
                            || stream.flush().await.is_err()
                        {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    }
    Ok(())
}

async fn handle_connection(
    mut stream: TcpStream,
    app: RuntimeContext,
    sessions: Arc<RwLock<HashMap<String, Instant>>>,
    expected_password: Arc<RwLock<String>>,
    shutdown_rx: watch::Receiver<bool>,
) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 4096];
    let mut expected_total: Option<usize> = None;

    let read_res = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let n = stream.read(&mut tmp).await?;
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if buf.len() > MAX_HTTP_REQ_BYTES {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Request too large",
                ));
            }
            if expected_total.is_none() {
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = std::str::from_utf8(&buf[..pos]).unwrap_or_default();
                    let content_len = head
                        .lines()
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

    // 1. Static embedded Svelte 5 frontend assets (all non-/api/* GET requests)
    if req.method == "GET" && !req.path.starts_with("/api/") {
        return serve_embedded_asset(&mut stream, &req.path).await;
    }

    let state = app.state();
    let lang_str = match state.lang() {
        crate::i18n::Lang::Fr => "fr",
        crate::i18n::Lang::En => "en",
    };

    // 2. Public Web UI Auth endpoints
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

    // 3. All remaining /api/* endpoints strictly require valid session authentication
    if !is_authenticated(&req.headers, &sessions).await {
        return write_json(
            &mut stream,
            "401 Unauthorized",
            &[],
            &json!({ "error": "Unauthorized" }),
        )
        .await;
    }

    // 4. Real-time Server-Sent Events stream (replaces Tauri `listen(...)` in browsers)
    if req.method == "GET" && req.path == "/api/events" {
        return serve_sse_events(stream, app, shutdown_rx).await;
    }

    // 5. Hot Web UI password update (`POST /api/auth/password`)
    if req.method == "POST" && req.path == "/api/auth/password" {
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
        return write_json(&mut stream, "200 OK", &[], &json!({ "ok": true })).await;
    }

    // 6. Universal IPC bridge (`POST /api/invoke`)
    if req.method == "POST" && req.path == "/api/invoke" {
        #[derive(Deserialize)]
        struct InvokeBody {
            cmd: String,
            #[serde(default)]
            args: Value,
        }
        let Ok(body) = serde_json::from_slice::<InvokeBody>(&req.body) else {
            return write_json(
                &mut stream,
                "400 Bad Request",
                &[],
                &json!({ "error": "Invalid invoke payload" }),
            )
            .await;
        };
        return match invoke::dispatch_invoke(&app, &body.cmd, body.args).await {
            Ok(data) => write_json(&mut stream, "200 OK", &[], &json!({ "ok": true, "data": data })).await,
            Err(err) => {
                write_json(
                    &mut stream,
                    "400 Bad Request",
                    &[],
                    &json!({ "error": err.to_string() }),
                )
                .await
            }
        };
    }

    write_json(
        &mut stream,
        "404 Not Found",
        &[],
        &json!({ "error": "Not found" }),
    )
    .await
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

    #[test]
    fn embedded_frontend_contains_index_html() {
        assert!(
            FrontendAssets::get("index.html").is_some(),
            "dist/index.html must be embedded via rust-embed"
        );
    }
}
