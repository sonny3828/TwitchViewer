use std::sync::Arc;

use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use base64::Engine;
use reqwest::Client;
use serde_json::json;
use tokio::sync::RwLock;

use crate::error::{AppError, AppResult};
use crate::twitch::constants::SPADE_FALLBACK_URL;

#[derive(Clone)]
pub struct SpadeClient {
    http: Client,
    cached_spade_url: Arc<RwLock<Option<String>>>,
}

impl SpadeClient {
    pub fn new(http: Client) -> Self {
        Self {
            http,
            cached_spade_url: Arc::new(RwLock::new(None)),
        }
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
    /// Returns the HTTP status code (`204` or `200`) on success.
    pub async fn send_minute_watched(
        &self,
        channel_id: &str,
        broadcast_id: &str,
        channel_login: &str,
        user_id: &str,
    ) -> AppResult<u16> {
        if channel_id.trim().is_empty() || broadcast_id.trim().is_empty() {
            return Err(AppError::Twitch(format!(
                "Missing channel_id or broadcast_id for {channel_login}"
            )));
        }
        let uid_num = user_id.trim().parse::<u64>().unwrap_or(0);
        if uid_num == 0 {
            return Err(AppError::Twitch(format!(
                "Invalid numeric user_id '{user_id}' for Spade minute-watched"
            )));
        }

        let spade_url = self.resolve_spade_url(channel_login).await;
        let encoded = build_minute_watched_payload(channel_id, broadcast_id, channel_login, user_id);

        let resp = self
            .http
            .post(&spade_url)
            .form(&[("data", encoded.as_str())])
            .send()
            .await?;

        let status = resp.status();
        let code = status.as_u16();
        if status.is_success() || code == 204 {
            Ok(code)
        } else {
            // Clear cached URL on ANY non-2xx so a stale or misresolved endpoint is never stuck
            *self.cached_spade_url.write().await = None;
            let body_snippet = resp
                .text()
                .await
                .unwrap_or_default()
                .chars()
                .take(120)
                .collect::<String>();
            Err(AppError::Twitch(format!(
                "HTTP {code} from {spade_url}{}",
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
        let html = self.http.get(&page_url).send().await.ok()?.text().await.ok()?;

        // 1. Check for a strict JSON property `"spade_url":"https://..."` directly in HTML
        if let Some(direct) = extract_json_spade_url(&html) {
            return Some(direct);
        }

        // 2. Locate Twitch's `settings.<hash>.js` asset and extract `"spade_url":"https://..."`
        let settings_js = extract_settings_js_url(&html)?;
        let js_body = self
            .http
            .get(&settings_js)
            .send()
            .await
            .ok()?
            .text()
            .await
            .ok()?;

        extract_json_spade_url(&js_body)
    }
}

pub fn build_minute_watched_payload(
    channel_id: &str,
    broadcast_id: &str,
    channel_login: &str,
    user_id: &str,
) -> String {
    let uid_num = user_id.trim().parse::<u64>().unwrap_or(0);
    let payload = json!([
        {
            "event": "minute-watched",
            "properties": {
                "broadcast_id": broadcast_id,
                "channel_id": channel_id,
                "channel": channel_login,
                "hidden": false,
                "live": true,
                "location": "channel",
                "logged_in": true,
                "muted": false,
                "player": "site",
                "user_id": uid_num
            }
        }
    ]);
    BASE64_STANDARD.encode(payload.to_string().as_bytes())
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
        let encoded = build_minute_watched_payload("111", "222", "streamer", "333");
        let decoded = BASE64_STANDARD.decode(encoded).unwrap();
        let val: serde_json::Value = serde_json::from_slice(&decoded).unwrap();
        assert_eq!(val[0]["event"], "minute-watched");
        assert_eq!(val[0]["properties"]["channel_id"], "111");
        assert_eq!(val[0]["properties"]["broadcast_id"], "222");
        assert_eq!(val[0]["properties"]["channel"], "streamer");
        assert_eq!(val[0]["properties"]["user_id"], 333);
        assert_eq!(val[0]["properties"]["hidden"], false);
        assert_eq!(val[0]["properties"]["live"], true);
        assert_eq!(val[0]["properties"]["logged_in"], true);
        assert_eq!(val[0]["properties"]["player"], "site");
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
