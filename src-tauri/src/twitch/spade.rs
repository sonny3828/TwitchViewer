use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use chrono::Utc;
use rand::Rng;
use reqwest::{Client, StatusCode};
use serde_json::{json, Map, Value};
use tokio::sync::RwLock;

use crate::error::{AppError, AppResult};
use crate::twitch::constants::{
    CLIENT_ID_DEVICE_TV, CLIENT_ID_WEB, DEFAULT_USER_AGENT, SPADE_FALLBACK_URL,
};

pub const SPADE_CONTENT_TYPE: &str = "application/x-www-form-urlencoded";

/// Always resolves a Drops-eligible Web `client_id` (`kimne78kx3ncx6brgo4mv6wki5h1ko`) for
/// Twitch Web Spade `minute-watched` payloads (`platform: "web"`, `player: "site"`,
/// `domain: "www.twitch.tv"`). Never allows a TV/Console OAuth `client_id`
/// (`ue6666qo983tsx6so1t0vnawi233wa`, excluded by Twitch from Drops) to leak into Spade.
pub fn resolve_spade_drops_client_id(raw_client_id: &str) -> &'static str {
    let trimmed = raw_client_id.trim();
    if trimmed == CLIENT_ID_DEVICE_TV || trimmed != CLIENT_ID_WEB {
        CLIENT_ID_WEB
    } else {
        CLIENT_ID_WEB
    }
}

/// Parameters required to send a valid Twitch Spade `minute-watched` beacon.
#[derive(Debug, Clone)]
pub struct SpadeMinuteWatchedParams<'a> {
    pub channel_id: &'a str,
    pub broadcast_id: &'a str,
    pub channel_login: &'a str,
    pub user_id: &'a str,
    pub user_login: &'a str,
    pub client_id: &'a str,
    pub access_token: Option<&'a str>,
    pub game_id: Option<&'a str>,
    pub game_name: Option<&'a str>,
    /// Per-slot isolated `client_session_id` (falls back to client-wide default if `None`).
    pub client_session_id: Option<&'a str>,
    /// Per-slot isolated `page_session_id` (falls back to client-wide default if `None`).
    pub page_session_id: Option<&'a str>,
    /// Exact 32-hex `play_session_id` registered on Usher HLS for this slot.
    pub play_session_id: Option<&'a str>,
    /// Selected HLS variant label (e.g. `"audio_only"`, `"160p30"`).
    pub quality: Option<&'a str>,
    /// `false` on the Drops-focused / foreground slot; `true` on the non-chosen slot during
    /// a dual-Drops conflict so it keeps earning 100% channel points without conflicting with Drops.
    pub hidden: bool,
}

#[derive(Debug, Clone)]
pub struct SpadeSendResult {
    pub status_code: u16,
    pub content_type: &'static str,
    pub decoded_json: String,
}

#[derive(Clone)]
pub struct SpadeClient {
    http: Client,
    cached_spade_url: Arc<RwLock<Option<String>>>,
    device_id: Arc<String>,
    client_session_id: Arc<String>,
    page_session_id: Arc<String>,
    app_session_id: Arc<String>,
}

impl SpadeClient {
    pub fn new(http: Client) -> Self {
        Self {
            http,
            cached_spade_url: Arc::new(RwLock::new(None)),
            device_id: Arc::new(generate_alphanumeric_id(32)),
            client_session_id: Arc::new(generate_hex_id(32)),
            page_session_id: Arc::new(generate_hex_id(32)),
            app_session_id: Arc::new(generate_hex_id(32)),
        }
    }

    pub fn device_id(&self) -> &str {
        self.device_id.as_str()
    }

    pub fn client_session_id(&self) -> &str {
        self.client_session_id.as_str()
    }

    pub fn page_session_id(&self) -> &str {
        self.page_session_id.as_str()
    }

    pub fn app_session_id(&self) -> &str {
        self.app_session_id.as_str()
    }

    /// Resolves and caches Twitch's Spade tracking URL lazily from `settings.<hash>.js`.
    /// Falls back cleanly to `https://spade.twitch.tv/track` if settings scraping fails.
    pub async fn resolve_spade_url(&self, channel_login: &str) -> String {
        if let Some(url) = self.cached_spade_url.read().await.clone() {
            return url;
        }

        let discovered = self
            .discover_spade_url(channel_login)
            .await
            .filter(|u| is_valid_spade_url(u))
            .unwrap_or_else(|| SPADE_FALLBACK_URL.to_string());

        *self.cached_spade_url.write().await = Some(discovered.clone());
        tracing::info!("Resolved Twitch Spade URL: {}", discovered);
        discovered
    }

    /// Sends a single `minute-watched` beacon event to Twitch's Spade collector
    /// (`application/x-www-form-urlencoded` with `data=<base64(json)>`).
    /// Strictly expects HTTP `204 No Content` as confirmation from Twitch.
    pub async fn send_minute_watched(
        &self,
        params: SpadeMinuteWatchedParams<'_>,
    ) -> AppResult<SpadeSendResult> {
        let channel_id = params.channel_id.trim();
        let broadcast_id = params.broadcast_id.trim();
        let channel_login = params.channel_login.trim().to_lowercase();
        let user_id = params.user_id.trim();
        let user_login = params.user_login.trim().to_lowercase();
        let effective_client_id = resolve_spade_drops_client_id(params.client_id);

        if channel_id.is_empty() || broadcast_id.is_empty() || channel_login.is_empty() {
            return Err(AppError::Twitch(format!(
                "Missing channel_id, broadcast_id or channel_login for '{}'",
                params.channel_login
            )));
        }
        if user_id.is_empty() || user_id.parse::<u64>().unwrap_or(0) == 0 {
            return Err(AppError::Twitch(format!(
                "Invalid numeric user_id '{}' for Spade minute-watched",
                params.user_id
            )));
        }

        let spade_url = self.resolve_spade_url(&channel_login).await;
        let slot_client_session_id = params
            .client_session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.client_session_id());
        let slot_page_session_id = params
            .page_session_id
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.page_session_id());

        let (decoded_json, encoded) = build_minute_watched_payload_with_json(
            channel_id,
            broadcast_id,
            &channel_login,
            user_id,
            &user_login,
            effective_client_id,
            self.device_id(),
            slot_client_session_id,
            slot_page_session_id,
            self.app_session_id(),
            params.play_session_id,
            params.quality,
            params.game_id,
            params.game_name,
            params.hidden,
        );

        // Spade is Twitch's analytics collector (matching Twitch Web & TwitchDropsMiner):
        // do NOT send mismatched `Authorization: OAuth <TV_token>` + `Client-Id` headers.
        let _ = params.access_token;
        let req = self
            .http
            .post(&spade_url)
            .header("User-Agent", DEFAULT_USER_AGENT)
            .header("X-Device-Id", self.device_id())
            .header("Client-Session-Id", slot_client_session_id)
            .header("Cookie", format!("unique_id={}", self.device_id()))
            .header("Origin", "https://www.twitch.tv")
            .header("Referer", format!("https://www.twitch.tv/{channel_login}"));

        // Strict `application/x-www-form-urlencoded` body: `data=<base64_payload>`
        let resp = req.form(&[("data", encoded.as_str())]).send().await?;

        let status = resp.status();
        let code = status.as_u16();
        if status == StatusCode::NO_CONTENT {
            Ok(SpadeSendResult {
                status_code: code,
                content_type: SPADE_CONTENT_TYPE,
                decoded_json,
            })
        } else {
            // Clear cached URL on ANY non-204 so a stale or misresolved endpoint is never stuck
            *self.cached_spade_url.write().await = None;
            let body_snippet = resp
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(160)
                .collect::<String>();
            Err(AppError::Twitch(format!(
                "Expected HTTP 204 from {spade_url}, got HTTP {code}{}",
                if body_snippet.is_empty() {
                    String::new()
                } else {
                    format!(" ({body_snippet})")
                }
            )))
        }
    }

    async fn discover_spade_url(&self, channel_login: &str) -> Option<String> {
        let page_url = format!("https://www.twitch.tv/{channel_login}");
        let html = self
            .http
            .get(&page_url)
            .header("User-Agent", DEFAULT_USER_AGENT)
            .send()
            .await
            .ok()?
            .text()
            .await
            .ok()?;

        // 1. Check for a strict JSON property `"spade_url":"https://..."` directly in HTML
        if let Some(direct) = extract_json_spade_url(&html) {
            return Some(direct);
        }

        // 2. Locate Twitch's `settings.<hash>.js` asset and extract `"spade_url":"https://..."`
        let settings_js = extract_settings_js_url(&html)?;
        let js_body = self
            .http
            .get(&settings_js)
            .header("User-Agent", DEFAULT_USER_AGENT)
            .send()
            .await
            .ok()?
            .text()
            .await
            .ok()?;

        extract_json_spade_url(&js_body)
    }
}

/// Builds the JSON payload and standard Base64 encoding expected by Twitch's Spade Drops tracker.
///
/// Aligns with Twitch Web / TwitchDropsMiner properties:
/// - Always includes `client_id`, `platform: "web"`, `player: "site"`, `location: "channel"`,
///   `domain`/`host`/`url`, `live`, `logged_in`, `is_authenticated`, `muted`, `hidden`, `tab_hidden`,
///   non-empty string IDs (`broadcast_id`, `channel_id`, `channel`, `user_id`, `login`),
///   session IDs (`device_id`, `client_session_id`, `page_session_id`, `app_session_id`), and `minutes_logged: 1`.
/// - Omits `game` and `game_id` completely ONLY when the stream has no valid category (`None`, empty, or `"0"`).
#[allow(clippy::too_many_arguments)]
pub fn build_minute_watched_payload_with_json(
    channel_id: &str,
    broadcast_id: &str,
    channel_login: &str,
    user_id: &str,
    user_login: &str,
    client_id: &str,
    device_id: &str,
    client_session_id: &str,
    page_session_id: &str,
    app_session_id: &str,
    play_session_id: Option<&str>,
    quality: Option<&str>,
    game_id: Option<&str>,
    game_name: Option<&str>,
    hidden: bool,
) -> (String, String) {
    let clean_channel = channel_login.trim().to_lowercase();
    let clean_login = user_login.trim().to_lowercase();
    let clean_client_id = resolve_spade_drops_client_id(client_id);
    let clean_quality = quality
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("160p30");

    let mut props = Map::new();
    props.insert("app_session_id".into(), Value::String(app_session_id.to_string()));
    props.insert("broadcast_id".into(), Value::String(broadcast_id.trim().to_string()));
    props.insert("channel".into(), Value::String(clean_channel.clone()));
    props.insert("channel_id".into(), Value::String(channel_id.trim().to_string()));
    props.insert("client_id".into(), Value::String(clean_client_id.to_string()));
    props.insert("client_session_id".into(), Value::String(client_session_id.to_string()));
    props.insert("client_time".into(), Value::String(Utc::now().to_rfc3339()));
    props.insert("content_mode".into(), Value::String("live".to_string()));
    props.insert("device_id".into(), Value::String(device_id.to_string()));
    props.insert("domain".into(), Value::String("www.twitch.tv".to_string()));
    props.insert("hidden".into(), Value::Bool(hidden));
    props.insert("host".into(), Value::String("www.twitch.tv".to_string()));
    props.insert("is_authenticated".into(), Value::Bool(true));
    props.insert("is_live".into(), Value::Bool(true));
    props.insert("live".into(), Value::Bool(true));
    props.insert("location".into(), Value::String("channel".to_string()));
    props.insert("logged_in".into(), Value::Bool(true));
    if !clean_login.is_empty() {
        props.insert("login".into(), Value::String(clean_login));
    }
    props.insert("minutes_logged".into(), Value::Number(1u64.into()));
    props.insert("muted".into(), Value::Bool(false));
    props.insert("page_session_id".into(), Value::String(page_session_id.to_string()));
    props.insert("platform".into(), Value::String("web".to_string()));
    if let Some(psid) = play_session_id.map(str::trim).filter(|s| !s.is_empty()) {
        props.insert("play_session_id".into(), Value::String(psid.to_string()));
    }
    props.insert("player".into(), Value::String("site".to_string()));
    props.insert("player_backend".into(), Value::String("mediaplayer".to_string()));
    props.insert("quality".into(), Value::String(clean_quality.to_string()));
    props.insert("tab_hidden".into(), Value::Bool(hidden));
    props.insert("url".into(), Value::String(format!("https://www.twitch.tv/{clean_channel}")));
    props.insert("user_id".into(), Value::String(user_id.trim().to_string()));
    props.insert("viewport_height".into(), Value::Number(720u64.into()));
    props.insert("viewport_width".into(), Value::Number(1280u64.into()));

    if let Some(gid) = sanitize_game_id(game_id) {
        props.insert("game_id".into(), Value::String(gid.to_string()));
    }
    if let Some(gname) = sanitize_game_name(game_name) {
        props.insert("game".into(), Value::String(gname.to_string()));
    }

    let payload = json!([
        {
            "event": "minute-watched",
            "properties": Value::Object(props)
        }
    ]);
    let json_str = payload.to_string();
    let encoded = BASE64_STANDARD.encode(json_str.as_bytes());
    (json_str, encoded)
}

#[allow(clippy::too_many_arguments)]
pub fn build_minute_watched_payload(
    channel_id: &str,
    broadcast_id: &str,
    channel_login: &str,
    user_id: &str,
    user_login: &str,
    client_id: &str,
    device_id: &str,
    client_session_id: &str,
    page_session_id: &str,
    app_session_id: &str,
    play_session_id: Option<&str>,
    quality: Option<&str>,
    game_id: Option<&str>,
    game_name: Option<&str>,
    hidden: bool,
) -> String {
    build_minute_watched_payload_with_json(
        channel_id,
        broadcast_id,
        channel_login,
        user_id,
        user_login,
        client_id,
        device_id,
        client_session_id,
        page_session_id,
        app_session_id,
        play_session_id,
        quality,
        game_id,
        game_name,
        hidden,
    )
    .1
}

fn sanitize_game_id(game_id: Option<&str>) -> Option<&str> {
    let trimmed = game_id?.trim();
    if trimmed.is_empty() || trimmed == "0" {
        None
    } else {
        Some(trimmed)
    }
}

fn sanitize_game_name(game_name: Option<&str>) -> Option<&str> {
    let trimmed = game_name?.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

fn generate_alphanumeric_id(len: usize) -> String {
    const CHARSET: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    let mut rng = rand::thread_rng();
    (0..len)
        .map(|_| CHARSET[rng.gen_range(0..CHARSET.len())] as char)
        .collect()
}

fn generate_hex_id(len: usize) -> String {
    const CHARSET: &[u8] = b"0123456789abcdef";
    let mut rng = rand::thread_rng();
    (0..len)
        .map(|_| CHARSET[rng.gen_range(0..CHARSET.len())] as char)
        .collect()
}

fn is_valid_spade_url(url: &str) -> bool {
    url.starts_with("https://")
        && !url.contains("gql.twitch.tv")
        && (url.contains("spade") || url.contains("video-edge") || url.contains("twitch.tv/track"))
}

fn extract_settings_js_url(html: &str) -> Option<String> {
    let marker = "settings.";
    let mut search = html;
    while let Some(pos) = search.find(marker) {
        let prefix = &search[..pos];
        if let Some(https_idx) = prefix.rfind("https://") {
            let candidate_start = &search[https_idx..];
            if let Some(end_idx) = candidate_start.find(".js") {
                let url = &candidate_start[..end_idx + 3];
                if !url.contains('"')
                    && !url.contains('\'')
                    && !url.contains(' ')
                    && (url.contains("twitchcdn.net")
                        || url.contains("jtvnw.net")
                        || url.contains("twitch.tv"))
                {
                    return Some(url.to_string());
                }
            }
        }
        search = &search[pos + marker.len()..];
    }
    None
}

/// Strictly extracts a JSON string value for key `"spade_url"` (e.g. `"spade_url":"https://..."`).
/// Refuses to match JavaScript property accesses like `window.__twilightSettings.spade_url`.
pub fn extract_json_spade_url(text: &str) -> Option<String> {
    let mut rest = text;
    let key = "\"spade_url\"";

    while let Some(idx) = rest.find(key) {
        let after_key = rest[idx + key.len()..].trim_start();
        if let Some(after_colon) = after_key.strip_prefix(':') {
            let after_ws = after_colon.trim_start();
            if let Some(after_quote) = after_ws.strip_prefix('"') {
                if let Some(end_quote) = after_quote.find('"') {
                    let candidate = &after_quote[..end_quote];
                    if is_valid_spade_url(candidate) {
                        return Some(candidate.to_string());
                    }
                }
            }
        }
        rest = &rest[idx + key.len()..];
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_base64_minute_watched_payload() {
        let encoded = build_minute_watched_payload(
            "111",
            "222",
            "streamer",
            "333",
            "myviewer",
            CLIENT_ID_WEB,
            "dev12345678901234567890123456789",
            "sess1234567890abcdef1234567890ab",
            "page1234567890abcdef1234567890ab",
            "apps1234567890abcdef1234567890ab",
            Some("play1234567890abcdef1234567890ab"),
            Some("audio_only"),
            Some("490377"),
            Some("Sea of Thieves"),
            false,
        );
        let decoded = BASE64_STANDARD.decode(encoded).unwrap();
        let val: serde_json::Value = serde_json::from_slice(&decoded).unwrap();
        assert_eq!(val[0]["event"], "minute-watched");
        assert_eq!(val[0]["properties"]["channel_id"], "111");
        assert_eq!(val[0]["properties"]["broadcast_id"], "222");
        assert_eq!(val[0]["properties"]["channel"], "streamer");
        assert_eq!(val[0]["properties"]["user_id"], "333");
        assert_eq!(val[0]["properties"]["login"], "myviewer");
        assert_eq!(val[0]["properties"]["client_id"], CLIENT_ID_WEB);
        assert_eq!(
            val[0]["properties"]["device_id"],
            "dev12345678901234567890123456789"
        );
        assert_eq!(
            val[0]["properties"]["client_session_id"],
            "sess1234567890abcdef1234567890ab"
        );
        assert_eq!(
            val[0]["properties"]["page_session_id"],
            "page1234567890abcdef1234567890ab"
        );
        assert_eq!(
            val[0]["properties"]["app_session_id"],
            "apps1234567890abcdef1234567890ab"
        );
        assert_eq!(
            val[0]["properties"]["play_session_id"],
            "play1234567890abcdef1234567890ab"
        );
        assert_eq!(val[0]["properties"]["player_backend"], "mediaplayer");
        assert_eq!(val[0]["properties"]["content_mode"], "live");
        assert_eq!(val[0]["properties"]["quality"], "audio_only");
        assert_eq!(val[0]["properties"]["viewport_width"], 1280);
        assert_eq!(val[0]["properties"]["viewport_height"], 720);
        assert_eq!(val[0]["properties"]["game_id"], "490377");
        assert_eq!(val[0]["properties"]["game"], "Sea of Thieves");
        assert_eq!(val[0]["properties"]["hidden"], false);
        assert_eq!(val[0]["properties"]["tab_hidden"], false);
        assert_eq!(val[0]["properties"]["live"], true);
        assert_eq!(val[0]["properties"]["is_live"], true);
        assert!(val[0]["properties"]["client_time"]
            .as_str()
            .map(|s| !s.is_empty())
            .unwrap_or(false));
        assert_eq!(val[0]["properties"]["logged_in"], true);
        assert_eq!(val[0]["properties"]["is_authenticated"], true);
        assert_eq!(val[0]["properties"]["muted"], false);
        assert_eq!(val[0]["properties"]["location"], "channel");
        assert_eq!(val[0]["properties"]["platform"], "web");
        assert_eq!(val[0]["properties"]["player"], "site");
        assert_eq!(val[0]["properties"]["domain"], "www.twitch.tv");
        assert_eq!(val[0]["properties"]["host"], "www.twitch.tv");
        assert_eq!(val[0]["properties"]["url"], "https://www.twitch.tv/streamer");
        assert_eq!(val[0]["properties"]["minutes_logged"], 1);

        let encoded_hidden = build_minute_watched_payload(
            "111",
            "222",
            "streamer",
            "333",
            "myviewer",
            CLIENT_ID_DEVICE_TV,
            "dev12345678901234567890123456789",
            "sess1234567890abcdef1234567890ab",
            "page1234567890abcdef1234567890ab",
            "apps1234567890abcdef1234567890ab",
            None,
            None,
            Some("490377"),
            Some("Sea of Thieves"),
            true,
        );
        let decoded_hidden = BASE64_STANDARD.decode(encoded_hidden).unwrap();
        let val_hidden: serde_json::Value = serde_json::from_slice(&decoded_hidden).unwrap();
        assert_eq!(val_hidden[0]["properties"]["hidden"], true);
        assert_eq!(val_hidden[0]["properties"]["tab_hidden"], true);
        assert_eq!(val_hidden[0]["properties"]["quality"], "160p30");
        // TV/Console OAuth client_id MUST NEVER leak into Spade — always overridden with Web client_id
        assert_eq!(val_hidden[0]["properties"]["client_id"], CLIENT_ID_WEB);
        assert_ne!(val_hidden[0]["properties"]["client_id"], CLIENT_ID_DEVICE_TV);
    }

    #[test]
    fn omits_game_and_zero_game_id_for_badge_campaigns_without_game() {
        let encoded = build_minute_watched_payload(
            "111",
            "222",
            "streamer",
            "333",
            "myviewer",
            CLIENT_ID_WEB,
            "dev12345678901234567890123456789",
            "sess1234567890abcdef1234567890ab",
            "page1234567890abcdef1234567890ab",
            "apps1234567890abcdef1234567890ab",
            None,
            None,
            Some("0"),
            Some("   "),
            false,
        );
        let decoded = BASE64_STANDARD.decode(encoded).unwrap();
        let val: serde_json::Value = serde_json::from_slice(&decoded).unwrap();
        let props = val[0]["properties"].as_object().unwrap();
        assert!(!props.contains_key("game_id"));
        assert!(!props.contains_key("game"));

        let encoded_none = build_minute_watched_payload(
            "111",
            "222",
            "streamer",
            "333",
            "myviewer",
            CLIENT_ID_WEB,
            "dev12345678901234567890123456789",
            "sess1234567890abcdef1234567890ab",
            "page1234567890abcdef1234567890ab",
            "apps1234567890abcdef1234567890ab",
            None,
            None,
            None,
            None,
            false,
        );
        let decoded_none = BASE64_STANDARD.decode(encoded_none).unwrap();
        let val_none: serde_json::Value = serde_json::from_slice(&decoded_none).unwrap();
        let props_none = val_none[0]["properties"].as_object().unwrap();
        assert!(!props_none.contains_key("game_id"));
        assert!(!props_none.contains_key("game"));
    }

    #[test]
    fn generates_stable_32_char_session_identifiers() {
        let client = SpadeClient::new(Client::new());
        assert_eq!(client.device_id().len(), 32);
        assert_eq!(client.client_session_id().len(), 32);
        assert_eq!(client.page_session_id().len(), 32);
        assert_eq!(client.app_session_id().len(), 32);
        assert!(client.device_id().chars().all(|c| c.is_ascii_alphanumeric()));
        assert!(client
            .client_session_id()
            .chars()
            .all(|c| c.is_ascii_hexdigit()));
        assert!(client
            .page_session_id()
            .chars()
            .all(|c| c.is_ascii_hexdigit()));
        assert!(client
            .app_session_id()
            .chars()
            .all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn extracts_spade_url_from_settings_js() {
        let sample = r#"window.__config={"spade_url":"https://spade.twitch.tv/track","other":1}"#;
        assert_eq!(
            extract_json_spade_url(sample).as_deref(),
            Some("https://spade.twitch.tv/track")
        );
    }

    #[test]
    fn does_not_misparse_js_property_access_into_gql_url() {
        // Real Twitch HTML pattern that previously caused https://gql.twitch.tv/gql to be cached!
        let real_html = r#"<script>var a=window.__twilightSettings&&window.__twilightSettings.spade_url;</script><script>fetch("https://gql.twitch.tv/gql")</script>"#;
        assert_eq!(extract_json_spade_url(real_html), None);
    }

    #[test]
    fn extracts_settings_js_from_twitch_preload_link() {
        let html = r#"<link rel="preload" href="https://assets.twitch.tv/config/settings.ceb8f706123d163ec15c38c1798c7270.js" as="script">"#;
        assert_eq!(
            extract_settings_js_url(html).as_deref(),
            Some("https://assets.twitch.tv/config/settings.ceb8f706123d163ec15c38c1798c7270.js")
        );
    }
}
