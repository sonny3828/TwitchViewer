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

    /// Resolves and caches Twitch's Spade tracking URL lazily.
    /// Falls back cleanly to `https://spade.twitch.tv/track` if settings scraping fails.
    pub async fn resolve_spade_url(&self, channel_login: &str) -> String {
        if let Some(url) = self.cached_spade_url.read().await.clone() {
            return url;
        }

        let discovered = self
            .discover_spade_url(channel_login)
            .await
            .unwrap_or_else(|| SPADE_FALLBACK_URL.to_string());

        *self.cached_spade_url.write().await = Some(discovered.clone());
        tracing::info!("Resolved Twitch Spade URL: {}", discovered);
        discovered
    }

    /// Sends a single `minute-watched` beacon event to Twitch's Spade collector.
    pub async fn send_minute_watched(
        &self,
        channel_id: &str,
        broadcast_id: &str,
        channel_login: &str,
        user_id: &str,
    ) -> AppResult<()> {
        let spade_url = self.resolve_spade_url(channel_login).await;
        let encoded = build_minute_watched_payload(channel_id, broadcast_id, channel_login, user_id);

        let resp = self
            .http
            .post(&spade_url)
            .form(&[("data", encoded.as_str())])
            .send()
            .await?;

        if resp.status().is_success() || resp.status().as_u16() == 204 {
            Ok(())
        } else {
            let status = resp.status();
            // Clear cached URL if collector returned 404/410 so it gets re-discovered next tick
            if status.as_u16() == 404 || status.as_u16() == 410 {
                *self.cached_spade_url.write().await = None;
            }
            Err(AppError::Twitch(format!(
                "Spade minute-watched rejeté pour {channel_login} (HTTP {status})"
            )))
        }
    }

    async fn discover_spade_url(&self, channel_login: &str) -> Option<String> {
        let page_url = format!("https://www.twitch.tv/{channel_login}");
        let html = self.http.get(&page_url).send().await.ok()?.text().await.ok()?;

        // Check if spade_url is directly embedded in HTML
        if let Some(direct) = extract_quoted_url_after(&html, "spade_url") {
            return Some(direct);
        }

        // Otherwise locate Twitch's settings.<hash>.js asset and extract spade_url from it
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

        extract_quoted_url_after(&js_body, "spade_url")
    }
}

pub fn build_minute_watched_payload(
    channel_id: &str,
    broadcast_id: &str,
    channel_login: &str,
    user_id: &str,
) -> String {
    let uid_num = user_id.parse::<u64>().unwrap_or(0);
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

fn extract_settings_js_url(html: &str) -> Option<String> {
    let marker = "settings.";
    let mut search = html;
    while let Some(pos) = search.find(marker) {
        let prefix = &search[..pos];
        if let Some(https_idx) = prefix.rfind("https://") {
            let candidate_start = &search[https_idx..];
            if let Some(end_idx) = candidate_start.find(".js") {
                let url = &candidate_start[..end_idx + 3];
                if url.contains("twitchcdn.net") || url.contains("jtvnw.net") || url.contains("twitch") {
                    return Some(url.to_string());
                }
            }
        }
        search = &search[pos + marker.len()..];
    }
    None
}

fn extract_quoted_url_after(text: &str, key: &str) -> Option<String> {
    let idx = text.find(key)?;
    let tail = &text[idx + key.len()..];
    let http_idx = tail.find("https://")?;
    let from_http = &tail[http_idx..];
    let end = from_http.find(|c| c == '"' || c == '\'' || c == ' ' || c == '\\')?;
    let url = &from_http[..end];
    if url.starts_with("https://") {
        Some(url.to_string())
    } else {
        None
    }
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
    }

    #[test]
    fn extracts_spade_url_from_settings_js() {
        let sample = r#"window.__config={"spade_url":"https://video-edge-abc.twitch.tv/v1/spade","other":1}"#;
        assert_eq!(
            extract_quoted_url_after(sample, "spade_url").as_deref(),
            Some("https://video-edge-abc.twitch.tv/v1/spade")
        );
    }
}
