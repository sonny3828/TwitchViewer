use std::time::Instant;

use rand::Rng;
use reqwest::{Client, StatusCode, Url};
use serde_json::Value;

use crate::error::{AppError, AppResult};
use crate::storage::secrets::StoredSession;
use crate::twitch::gql::TwitchGqlClient;

const USHER_HLS_BASE: &str = "https://usher.ttvnw.net/api/channel/hls";

/// Lightweight zero-video-decode HLS session attached to the single active Drops-focused slot.
/// Holds isolated per-slot session identifiers (`play_session_id`, `client_session_id`,
/// `page_session_id`) linked directly to Spade `minute-watched` telemetry.
#[derive(Debug, Clone)]
pub struct HlsSession {
    pub channel_id: String,
    pub channel_login: String,
    pub broadcast_id: String,
    pub play_session_id: String,
    pub client_session_id: String,
    pub page_session_id: String,
    pub variant_url: String,
    pub quality: String,
    pub client_id_used: String,
    pub user_agent_used: String,
    pub user_id_authenticated: bool,
    pub forbidden: bool,
    pub forbidden_reason: Option<String>,
    pub confirmed_logged: bool,
    pub last_segment_head_at: Option<Instant>,
}

/// Summary returned after a successful zero-bandwidth HLS playlist chunk `HEAD` cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HlsHeartbeatReport {
    pub chunks_checked: usize,
    pub status_code: u16,
}

#[derive(Debug)]
pub enum HlsHeartbeatError {
    /// Playlist or segment returned 401/403/404 or JSON error -> PlaybackAccessToken / Usher session expired and must be renewed.
    SessionExpired(u16),
    /// Transient HTTP or parse failure.
    Other(String),
}

impl std::fmt::Display for HlsHeartbeatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SessionExpired(code) => write!(f, "HLS session expired (HTTP {code})"),
            Self::Other(msg) => write!(f, "{msg}"),
        }
    }
}

/// Generates a 32-character lowercase hexadecimal session identifier.
pub fn generate_hex_session_id() -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut rng = rand::thread_rng();
    (0..32)
        .map(|_| HEX[rng.gen_range(0..HEX.len())] as char)
        .collect()
}

/// Builds the authenticated Twitch Usher master `.m3u8` URL.
/// Strictly omits `allow_audio_only=true` (aligned with TwitchDropsMiner) so Usher serves
/// video variants (e.g. `160p30`) eligible for Twitch Drops watch-time tracking.
pub fn build_usher_master_url(
    channel_login: &str,
    client_id: &str,
    token_value: &str,
    signature: &str,
    play_session_id: &str,
    p_random: u32,
) -> AppResult<String> {
    let login = channel_login.trim().to_lowercase();
    let base = format!("{USHER_HLS_BASE}/{login}.m3u8");
    let p_str = p_random.to_string();
    let url = Url::parse_with_params(
        &base,
        &[
            ("client_id", client_id),
            ("token", token_value),
            ("sig", signature),
            ("allow_source", "true"),
            ("fast_bread", "true"),
            ("play_session_id", play_session_id),
            ("player_backend", "mediaplayer"),
            ("supported_codecs", "av1,h265,h264"),
            ("p", p_str.as_str()),
        ],
    )
    .map_err(|err| AppError::Twitch(format!("Invalid Usher HLS URL: {err}")))?;
    Ok(url.to_string())
}

/// Opens a new authenticated Usher HLS session for the active Drops slot:
/// 1. Calls `PlaybackAccessToken` and inspects `value` JSON for authenticated `user_id`.
/// 2. Generates isolated 32-char hex `play_session_id`, `client_session_id`, `page_session_id`.
/// 3. Fetches `https://usher.ttvnw.net/api/channel/hls/<channel>.m3u8` (without `allow_audio_only`)
///    and selects the lowest-bandwidth **video** variant (e.g. `160p30`, never `audio_only`).
pub async fn open_hls_session(
    http: &Client,
    gql: &TwitchGqlClient,
    session: &StoredSession,
    channel_id: &str,
    channel_login: &str,
    broadcast_id: &str,
) -> AppResult<HlsSession> {
    let login = channel_login.trim().to_lowercase();
    let playback = gql.fetch_playback_access_token(session, &login).await?;

    let play_session_id = generate_hex_session_id();
    let client_session_id = generate_hex_session_id();
    let page_session_id = generate_hex_session_id();
    let p_random: u32 = rand::thread_rng().gen_range(100_000..=999_999);

    let master_url = build_usher_master_url(
        &login,
        &playback.client_id_used,
        &playback.value,
        &playback.signature,
        &play_session_id,
        p_random,
    )?;

    let resp = http
        .get(&master_url)
        .header("User-Agent", &playback.user_agent_used)
        .header("Origin", "https://www.twitch.tv")
        .header("Referer", format!("https://www.twitch.tv/{login}"))
        .send()
        .await?;

    let status = resp.status();
    if !status.is_success() {
        let code = status.as_u16();
        let snippet: String = resp
            .text()
            .await
            .unwrap_or_default()
            .chars()
            .take(140)
            .collect();
        return Err(AppError::Twitch(format!(
            "Usher HLS master playlist failed for '{login}' (HTTP {code}){}",
            if snippet.is_empty() {
                String::new()
            } else {
                format!(": {snippet}")
            }
        )));
    }

    let master_body = resp.text().await?;
    if let Some(json_err) = extract_hls_json_error(&master_body) {
        return Err(AppError::Twitch(format!(
            "Usher HLS error for '{login}': {json_err}"
        )));
    }

    let (quality, variant_url) = parse_lowest_video_variant(&master_body).ok_or_else(|| {
        AppError::Twitch(format!(
            "No playable HLS video variant found in Usher master playlist for '{login}'"
        ))
    })?;

    Ok(HlsSession {
        channel_id: channel_id.to_string(),
        channel_login: login,
        broadcast_id: broadcast_id.to_string(),
        play_session_id,
        client_session_id,
        page_session_id,
        variant_url,
        quality,
        client_id_used: playback.client_id_used,
        user_agent_used: playback.user_agent_used,
        user_id_authenticated: playback.user_id_authenticated,
        forbidden: playback.forbidden,
        forbidden_reason: playback.forbidden_reason,
        confirmed_logged: false,
        last_segment_head_at: None,
    })
}

/// Performs a zero-bandwidth HLS video watch heartbeat (exact TwitchDropsMiner Oct 2026 protocol):
/// 1. `GET` (with `Connection: close`) on the lowest video variant `.m3u8` to read all live chunk URLs.
/// 2. `HEAD` (never `GET` — zero video bytes downloaded) on EVERY chunk URL in the playlist
///    so Twitch's CDN/Drops aggregator registers continuous live video playback (~20s cadence).
pub async fn heartbeat_hls_segment(
    http: &Client,
    hls: &HlsSession,
) -> Result<HlsHeartbeatReport, HlsHeartbeatError> {
    let referer = format!("https://www.twitch.tv/{}", hls.channel_login);

    // Twitch CDN forcibly closes keep-alive sockets after serving media playlists;
    // send `Connection: close` cleanly (matching TwitchDropsMiner channel.py).
    let playlist_resp = http
        .get(&hls.variant_url)
        .header("User-Agent", &hls.user_agent_used)
        .header("Origin", "https://www.twitch.tv")
        .header("Referer", &referer)
        .header("Connection", "close")
        .send()
        .await
        .map_err(|e| HlsHeartbeatError::Other(format!("Variant playlist network error: {e}")))?;

    let pl_status = playlist_resp.status();
    if pl_status == StatusCode::UNAUTHORIZED
        || pl_status == StatusCode::FORBIDDEN
        || pl_status == StatusCode::NOT_FOUND
    {
        return Err(HlsHeartbeatError::SessionExpired(pl_status.as_u16()));
    }
    if !pl_status.is_success() {
        return Err(HlsHeartbeatError::Other(format!(
            "Variant playlist HTTP {}",
            pl_status.as_u16()
        )));
    }

    let media_m3u8 = playlist_resp
        .text()
        .await
        .map_err(|e| HlsHeartbeatError::Other(format!("Variant playlist read error: {e}")))?;

    if let Some(json_err) = extract_hls_json_error(&media_m3u8) {
        return Err(HlsHeartbeatError::Other(format!(
            "Variant playlist error: {json_err}"
        )));
    }

    let segment_urls = parse_all_segment_urls(&media_m3u8, &hls.variant_url);
    if segment_urls.is_empty() {
        return Err(HlsHeartbeatError::Other(
            "No media segment URLs found in variant playlist".to_string(),
        ));
    }

    let mut checked = 0usize;
    let mut last_status = 200u16;

    // Strictly HEAD on every chunk in the live window — zero video bytes downloaded
    for seg_url in &segment_urls {
        let head_resp = http
            .head(seg_url)
            .header("User-Agent", &hls.user_agent_used)
            .header("Origin", "https://www.twitch.tv")
            .header("Referer", &referer)
            .send()
            .await
            .map_err(|e| HlsHeartbeatError::Other(format!("Segment HEAD network error: {e}")))?;

        let seg_status = head_resp.status();
        if seg_status == StatusCode::UNAUTHORIZED || seg_status == StatusCode::FORBIDDEN {
            return Err(HlsHeartbeatError::SessionExpired(seg_status.as_u16()));
        }
        if !seg_status.is_success() {
            return Err(HlsHeartbeatError::Other(format!(
                "Segment HEAD HTTP {}",
                seg_status.as_u16()
            )));
        }
        last_status = seg_status.as_u16();
        checked += 1;
    }

    Ok(HlsHeartbeatReport {
        chunks_checked: checked,
        status_code: last_status,
    })
}

/// Detects JSON error bodies sometimes returned by Usher / Weaver with HTTP 200
/// (e.g. `[{"error": "transcode does not exist"}]` or `{"error": "..."}`).
pub fn extract_hls_json_error(body: &str) -> Option<String> {
    let trimmed = body.trim();
    if !trimmed.starts_with('{') && !trimmed.starts_with('[') {
        return None;
    }
    let val: Value = serde_json::from_str(trimmed).ok()?;
    let target = match &val {
        Value::Array(arr) => arr.first()?,
        single => single,
    };
    target
        .get("error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

/// Parses a Twitch Usher master `.m3u8` and returns `(quality_label, variant_url)` for the
/// lowest-bandwidth **VIDEO** variant (e.g. `160p30`).
/// Strictly excludes `audio_only` whenever any video variant is present, because Twitch Drops
/// watch-time validation requires an active video stream (matching TwitchDropsMiner).
pub fn parse_lowest_video_variant(master_m3u8: &str) -> Option<(String, String)> {
    let lines: Vec<&str> = master_m3u8.lines().map(str::trim).collect();
    let mut best_video: Option<(u64, String, String)> = None;
    let mut fallback_any: Option<(u64, String, String)> = None;
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let bandwidth = extract_u64_attr(attrs, "BANDWIDTH").unwrap_or(u64::MAX);
            let video_attr = extract_quoted_attr(attrs, "VIDEO");
            let name_attr = extract_quoted_attr(attrs, "NAME");
            let resolution_attr = extract_unquoted_attr(attrs, "RESOLUTION");
            let quality = video_attr
                .clone()
                .or_else(|| name_attr.clone())
                .or_else(|| resolution_attr.clone())
                .unwrap_or_else(|| "160p30".to_string());

            let is_audio_only = quality.eq_ignore_ascii_case("audio_only")
                || video_attr
                    .as_deref()
                    .map(|v| v.eq_ignore_ascii_case("audio_only"))
                    .unwrap_or(false)
                || name_attr
                    .as_deref()
                    .map(|v| v.eq_ignore_ascii_case("audio_only"))
                    .unwrap_or(false)
                || (resolution_attr.is_none()
                    && extract_quoted_attr(attrs, "CODECS")
                        .map(|c| {
                            let lower = c.to_ascii_lowercase();
                            !lower.contains("avc")
                                && !lower.contains("hev")
                                && !lower.contains("hvc")
                                && !lower.contains("av01")
                        })
                        .unwrap_or(false));

            // Find the next non-empty, non-comment URI line
            let mut j = i + 1;
            while j < lines.len() {
                let candidate = lines[j];
                if !candidate.is_empty() && !candidate.starts_with('#') {
                    if !is_audio_only {
                        let is_better = best_video
                            .as_ref()
                            .map(|(best_bw, _, _)| bandwidth < *best_bw)
                            .unwrap_or(true);
                        if is_better {
                            best_video = Some((bandwidth, quality.clone(), candidate.to_string()));
                        }
                    }
                    let is_better_any = fallback_any
                        .as_ref()
                        .map(|(best_bw, _, _)| bandwidth < *best_bw)
                        .unwrap_or(true);
                    if is_better_any {
                        fallback_any = Some((bandwidth, quality, candidate.to_string()));
                    }
                    i = j;
                    break;
                }
                j += 1;
            }
        }
        i += 1;
    }

    best_video
        .or(fallback_any)
        .map(|(_, q, url)| (q, url))
}

/// Alias kept for backward compatibility with existing callers/tests.
pub fn parse_lowest_bandwidth_variant(master_m3u8: &str) -> Option<(String, String)> {
    parse_lowest_video_variant(master_m3u8)
}

/// Extracts all media segment URLs (`.ts` / `.m4s` / edge segments) from a media `.m3u8` playlist
/// in chronological order, resolving relative paths cleanly against `playlist_url`.
pub fn parse_all_segment_urls(media_m3u8: &str, playlist_url: &str) -> Vec<String> {
    let base = Url::parse(playlist_url).ok();
    media_m3u8
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|uri| {
            if uri.starts_with("http://") || uri.starts_with("https://") {
                Some(uri.to_string())
            } else {
                base.as_ref()
                    .and_then(|b| b.join(uri).ok())
                    .map(|u| u.to_string())
            }
        })
        .collect()
}

/// Extracts the last segment URL from a media `.m3u8` playlist.
pub fn parse_last_segment_url(media_m3u8: &str, playlist_url: &str) -> Option<String> {
    parse_all_segment_urls(media_m3u8, playlist_url).pop()
}

fn extract_u64_attr(attrs: &str, key: &str) -> Option<u64> {
    let raw = extract_unquoted_attr(attrs, key)?;
    raw.parse::<u64>().ok()
}

fn extract_quoted_attr(attrs: &str, key: &str) -> Option<String> {
    let pattern = format!("{key}=\"");
    let start = attrs.find(&pattern)? + pattern.len();
    let rest = &attrs[start..];
    let end = rest.find('"')?;
    let val = rest[..end].trim();
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

fn extract_unquoted_attr(attrs: &str, key: &str) -> Option<String> {
    let pattern = format!("{key}=");
    let start = attrs.find(&pattern)? + pattern.len();
    let rest = &attrs[start..];
    let end = rest.find(',').unwrap_or(rest.len());
    let val = rest[..end].trim().trim_matches('"');
    if val.is_empty() {
        None
    } else {
        Some(val.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_lowest_video_variant_and_never_picks_audio_only() {
        let master = r#"#EXTM3U
#EXT-X-TWITCH-INFO:NODE="video-edge-01"
#EXT-X-STREAM-INF:BANDWIDTH=6200000,RESOLUTION=1920x1080,CODECS="avc1.64002A,mp4a.40.2",VIDEO="chunked"
https://video-weaver.cdg02.hls.ttvnw.net/v1/playlist/source.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=230000,RESOLUTION=284x160,CODECS="avc1.4D401F,mp4a.40.2",VIDEO="160p30"
https://video-weaver.cdg02.hls.ttvnw.net/v1/playlist/160p.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=128000,CODECS="mp4a.40.2",VIDEO="audio_only"
https://video-weaver.cdg02.hls.ttvnw.net/v1/playlist/audio.m3u8
"#;
        let (quality, url) = parse_lowest_video_variant(master).unwrap();
        assert_eq!(quality, "160p30");
        assert_eq!(
            url,
            "https://video-weaver.cdg02.hls.ttvnw.net/v1/playlist/160p.m3u8"
        );
    }

    #[test]
    fn extracts_all_segment_urls_and_last_segment_absolute_and_relative() {
        let media_abs = r#"#EXTM3U
#EXT-X-TARGETDURATION:2
#EXTINF:2.000,live
https://video-edge.ttvnw.net/seg-101.ts
#EXTINF:2.000,live
https://video-edge.ttvnw.net/seg-102.ts
#EXTINF:2.000,live
https://video-edge.ttvnw.net/seg-103.ts
"#;
        let all = parse_all_segment_urls(media_abs, "https://video-weaver.ttvnw.net/v1/play.m3u8");
        assert_eq!(
            all,
            vec![
                "https://video-edge.ttvnw.net/seg-101.ts",
                "https://video-edge.ttvnw.net/seg-102.ts",
                "https://video-edge.ttvnw.net/seg-103.ts",
            ]
        );
        assert_eq!(
            parse_last_segment_url(media_abs, "https://video-weaver.ttvnw.net/v1/play.m3u8")
                .as_deref(),
            Some("https://video-edge.ttvnw.net/seg-103.ts")
        );

        let media_rel = r#"#EXTM3U
#EXTINF:2.000,live
seg-55.m4s
"#;
        assert_eq!(
            parse_last_segment_url(media_rel, "https://video-weaver.ttvnw.net/v1/playlist/160p.m3u8")
                .as_deref(),
            Some("https://video-weaver.ttvnw.net/v1/playlist/seg-55.m4s")
        );
    }

    #[test]
    fn builds_valid_usher_master_url_without_audio_only() {
        let url_str = build_usher_master_url(
            "MyChannel",
            "kd1unb4b3q4t58fwlpcbzcbnm76a8fp",
            r#"{"channel":"mychannel","expires":12345,"user_id":42}"#,
            "deadbeefsig",
            "0123456789abcdef0123456789abcdef",
            543210,
        )
        .unwrap();

        let parsed = Url::parse(&url_str).unwrap();
        assert_eq!(parsed.host_str(), Some("usher.ttvnw.net"));
        assert_eq!(parsed.path(), "/api/channel/hls/mychannel.m3u8");
        let params: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(
            params.get("client_id").map(String::as_str),
            Some("kd1unb4b3q4t58fwlpcbzcbnm76a8fp")
        );
        assert_eq!(params.get("sig").map(String::as_str), Some("deadbeefsig"));
        assert_eq!(params.get("allow_source").map(String::as_str), Some("true"));
        assert!(
            !params.contains_key("allow_audio_only"),
            "allow_audio_only must NOT be requested for Drops video streams"
        );
        assert_eq!(params.get("fast_bread").map(String::as_str), Some("true"));
        assert_eq!(
            params.get("play_session_id").map(String::as_str),
            Some("0123456789abcdef0123456789abcdef")
        );
        assert_eq!(
            params.get("player_backend").map(String::as_str),
            Some("mediaplayer")
        );
        assert_eq!(
            params.get("supported_codecs").map(String::as_str),
            Some("av1,h265,h264")
        );
        assert_eq!(params.get("p").map(String::as_str), Some("543210"));
    }

    #[test]
    fn detects_json_error_bodies_returned_by_usher() {
        assert_eq!(
            extract_hls_json_error(r#"[{"error":"transcode does not exist"}]"#).as_deref(),
            Some("transcode does not exist")
        );
        assert_eq!(
            extract_hls_json_error(r#"{"error":"offline"}"#).as_deref(),
            Some("offline")
        );
        assert_eq!(extract_hls_json_error("#EXTM3U\n#EXT-X-VERSION:3"), None);
    }
}
