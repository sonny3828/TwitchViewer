use std::collections::HashMap;
use std::time::{Duration, Instant};

use chrono::Utc;
use reqwest::{Client, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc;

use crate::engine::giveaway::GiveawayConfidence;
use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::models::config::{
    DiscordWebhookConfig, WebhookEventRule, WebhookEventType, WebhookSourceFilter,
};
use crate::models::state::AppState;

const MIN_SPACING_PER_WEBHOOK_MS: u64 = 500;
const DEDUP_COOLDOWN_SECS: u64 = 30;

// Discord embed sidebar colors
const COLOR_GIVEAWAY_PURPLE: u32 = 0x9146FF;
const COLOR_GIVEAWAY_GOLD: u32 = 0xF59E0B;
const COLOR_REWARD_GREEN: u32 = 0x10B981;
const COLOR_LIVE_BLUE: u32 = 0x3B82F6;
const COLOR_OFFLINE_SLATE: u32 = 0x64748B;
const COLOR_MENTION_AMBER: u32 = 0xF59E0B;
const COLOR_SYSTEM_RED: u32 = 0xEF4444;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscordEventSource {
    MainChannel,
    Radar,
    System,
}

#[derive(Debug, Clone)]
pub struct DiscordDispatchEvent {
    pub event_type: WebhookEventType,
    pub source: DiscordEventSource,
    pub channel_login: Option<String>,
    pub source_tags: Vec<String>,
    pub title_override: Option<String>,
    pub description: Option<String>,
    pub command: Option<String>,
    pub confidence: Option<GiveawayConfidence>,
    pub unique_users: Option<usize>,
    pub stream_title: Option<String>,
    pub game_name: Option<String>,
    pub viewer_count: Option<u64>,
    pub amount_label: Option<String>,
    pub balance: Option<u64>,
    pub source_channel_login: Option<String>,
    pub mention_sender: Option<String>,
    pub mention_message: Option<String>,
    pub url_override: Option<String>,
    pub timestamp_unix: i64,
}

impl DiscordDispatchEvent {
    pub fn new(event_type: WebhookEventType, source: DiscordEventSource) -> Self {
        Self {
            event_type,
            source,
            channel_login: None,
            source_tags: Vec::new(),
            title_override: None,
            description: None,
            command: None,
            confidence: None,
            unique_users: None,
            stream_title: None,
            game_name: None,
            viewer_count: None,
            amount_label: None,
            balance: None,
            source_channel_login: None,
            mention_sender: None,
            mention_message: None,
            url_override: None,
            timestamp_unix: Utc::now().timestamp(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscordTestResult {
    pub status_code: u16,
    pub message: String,
}

/// Validates that a URL is an official Discord Webhook URL.
pub fn is_valid_discord_webhook_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    let prefixes = [
        "https://discord.com/api/webhooks/",
        "https://discordapp.com/api/webhooks/",
        "https://ptb.discord.com/api/webhooks/",
        "https://canary.discord.com/api/webhooks/",
    ];
    let Some(rest) = prefixes.iter().find_map(|p| trimmed.strip_prefix(p)) else {
        return false;
    };
    let clean_path = rest.split('?').next().unwrap_or_default();
    let mut parts = clean_path.split('/');
    let id = parts.next().unwrap_or_default();
    let token = parts.next().unwrap_or_default();
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_digit())
        && token.len() >= 16
        && !token.contains(' ')
}

/// Detects whole-word `@<own_login>` or `<own_login>` mentions in a Twitch chat message,
/// case-insensitively, while ignoring messages sent by the user themselves.
pub fn detect_chat_mention(text: &str, own_login: &str, sender_username: &str) -> bool {
    let target = own_login.trim().to_lowercase();
    if target.len() < 3 {
        return false;
    }
    if sender_username.trim().eq_ignore_ascii_case(&target) {
        return false;
    }

    let lower_text = text.to_lowercase();
    let bytes = lower_text.as_bytes();
    let target_bytes = target.as_bytes();
    let tlen = target_bytes.len();

    let mut search_from = 0usize;
    while search_from + tlen <= bytes.len() {
        let Some(rel) = lower_text[search_from..].find(&target) else {
            break;
        };
        let start = search_from + rel;
        let end = start + tlen;

        // Character before match must be start-of-string, '@', or non-username-char
        let left_ok = if start == 0 {
            true
        } else {
            let prev = bytes[start - 1];
            if prev == b'@' {
                // Ensure '@' itself isn't preceded by an alphanumeric char (e.g. email foo@bar)
                start == 1 || !is_twitch_ident_byte(bytes[start - 2])
            } else {
                !is_twitch_ident_byte(prev)
            }
        };

        // Character after match must be end-of-string or non-username-char
        let right_ok = if end == bytes.len() {
            true
        } else {
            !is_twitch_ident_byte(bytes[end])
        };

        if left_ok && right_ok {
            return true;
        }
        search_from = start + 1;
    }

    false
}

fn is_twitch_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Spawns the 100% pure-Rust background Discord Webhook dispatcher worker.
/// Runs continuously in Tokio even when WebView2 is destroyed in System Tray.
pub fn spawn_discord_worker(app: AppHandle) {
    let (tx, mut rx) = mpsc::channel::<DiscordDispatchEvent>(256);

    let app_init = app.clone();
    tauri::async_runtime::spawn(async move {
        {
            let state = app_init.state::<AppState>();
            *state.discord_tx.write().await = Some(tx);
        }

        let mut last_sent_per_webhook: HashMap<String, Instant> = HashMap::new();
        let mut dedup_map: HashMap<(String, String, WebhookEventType), Instant> = HashMap::new();

        while let Some(ev) = rx.recv().await {
            let now = Instant::now();
            // Periodic lightweight prune of dedup cache
            if dedup_map.len() > 256 {
                dedup_map.retain(|_, &mut exp| now < exp);
            }

            let (webhooks, http, lang) = {
                let state = app_init.state::<AppState>();
                let whs = state.config.read().await.discord_webhooks.clone();
                (whs, state.http.clone(), state.lang())
            };

            if webhooks.is_empty() {
                continue;
            }

            let channel_key = ev
                .channel_login
                .as_deref()
                .unwrap_or("_global")
                .to_lowercase();

            for wh in &webhooks {
                let Some(rule) = webhook_matches_event(wh, &ev) else {
                    continue;
                };

                // 30s anti-duplicate cooldown per (webhook_id, channel, event_type)
                let dedup_key = (wh.id.clone(), channel_key.clone(), ev.event_type);
                if let Some(&expires_at) = dedup_map.get(&dedup_key) {
                    if now < expires_at {
                        continue;
                    }
                }
                dedup_map.insert(dedup_key, now + Duration::from_secs(DEDUP_COOLDOWN_SECS));

                // Minimum spacing (~500ms) per webhook
                if let Some(&prev) = last_sent_per_webhook.get(&wh.id) {
                    let elapsed = prev.elapsed();
                    let min_gap = Duration::from_millis(MIN_SPACING_PER_WEBHOOK_MS);
                    if elapsed < min_gap {
                        tokio::time::sleep(min_gap - elapsed).await;
                    }
                }

                let payload = build_discord_payload(wh, rule, &ev, lang);
                match post_webhook_with_retry(&http, &wh.webhook_url, &payload).await {
                    Ok(_) => {
                        last_sent_per_webhook.insert(wh.id.clone(), Instant::now());
                    }
                    Err(err) => {
                        tracing::warn!(
                            "Discord webhook '{}' delivery failed ({:?}): {err}",
                            wh.name,
                            ev.event_type
                        );
                    }
                }
            }
        }
    });
}

/// Checks if a webhook is enabled, has a valid URL, subscribes to `ev.event_type`,
/// and passes its `source_filter` and `tag_filters`.
pub fn webhook_matches_event<'a>(
    wh: &'a DiscordWebhookConfig,
    ev: &DiscordDispatchEvent,
) -> Option<&'a WebhookEventRule> {
    if !wh.enabled || !is_valid_discord_webhook_url(&wh.webhook_url) {
        return None;
    }

    let rule = wh.events.iter().find(|r| r.event_type == ev.event_type)?;

    // System alerts bypass channel source/tag filters so critical notifications always deliver
    if ev.source != DiscordEventSource::System {
        match wh.source_filter {
            WebhookSourceFilter::All => {}
            WebhookSourceFilter::MainChannelsOnly => {
                if ev.source != DiscordEventSource::MainChannel {
                    return None;
                }
            }
            WebhookSourceFilter::RadarOnly => {
                if ev.source != DiscordEventSource::Radar {
                    return None;
                }
            }
        }

        let active_tags: Vec<&str> = wh
            .tag_filters
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        if !active_tags.is_empty() {
            let matched = active_tags.iter().any(|wanted| {
                ev.source_tags
                    .iter()
                    .any(|st| st.eq_ignore_ascii_case(wanted))
                    || ev
                        .game_name
                        .as_deref()
                        .map(|g| g.eq_ignore_ascii_case(wanted))
                        .unwrap_or(false)
                    || ev
                        .channel_login
                        .as_deref()
                        .map(|c| c.eq_ignore_ascii_case(wanted))
                        .unwrap_or(false)
            });
            if !matched {
                return None;
            }
        }
    }

    Some(rule)
}

/// Formats `mention_target` into an external Discord `"content"` string and matching `"allowed_mentions"` object.
/// Supports `@here`, `@everyone`, raw numeric Role IDs (`123456789...` -> `<@&123456789...>`),
/// explicit `<@&ROLE_ID>`, and user mentions `<@USER_ID>` / `user:USER_ID`.
pub fn build_mention_content_and_allowed(mention_target: Option<&str>) -> (String, Value) {
    let raw = mention_target.unwrap_or_default().trim();
    if raw.is_empty() {
        return (
            String::new(),
            json!({ "parse": [] }),
        );
    }

    let mut tokens: Vec<String> = Vec::new();
    let mut parse_everyone = false;
    let mut role_ids: Vec<String> = Vec::new();
    let mut user_ids: Vec<String> = Vec::new();

    for piece in raw.split([',', ';', ' ']) {
        let p = piece.trim();
        if p.is_empty() {
            continue;
        }
        let lower = p.to_lowercase();
        if lower == "@here" {
            parse_everyone = true;
            if !tokens.iter().any(|t| t == "@here") {
                tokens.push("@here".to_string());
            }
        } else if lower == "@everyone" {
            parse_everyone = true;
            if !tokens.iter().any(|t| t == "@everyone") {
                tokens.push("@everyone".to_string());
            }
        } else if let Some(inner) = p.strip_prefix("<@&").and_then(|s| s.strip_suffix('>')) {
            if !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_digit()) {
                let formatted = format!("<@&{inner}>");
                if !role_ids.iter().any(|r| r == inner) {
                    role_ids.push(inner.to_string());
                    tokens.push(formatted);
                }
            }
        } else if let Some(inner) = p
            .strip_prefix("<@!")
            .or_else(|| p.strip_prefix("<@"))
            .and_then(|s| s.strip_suffix('>'))
        {
            if !inner.is_empty() && inner.bytes().all(|b| b.is_ascii_digit()) {
                let formatted = format!("<@{inner}>");
                if !user_ids.iter().any(|u| u == inner) {
                    user_ids.push(inner.to_string());
                    tokens.push(formatted);
                }
            }
        } else if let Some(uid) = lower.strip_prefix("user:") {
            let clean = uid.trim();
            if !clean.is_empty() && clean.bytes().all(|b| b.is_ascii_digit()) {
                if !user_ids.iter().any(|u| u == clean) {
                    user_ids.push(clean.to_string());
                    tokens.push(format!("<@{clean}>"));
                }
            }
        } else if p.len() >= 15 && p.bytes().all(|b| b.is_ascii_digit()) {
            // Raw Discord Snowflake pasted directly -> format automatically as Role ping `<@&ROLE_ID>`
            if !role_ids.iter().any(|r| r == p) {
                role_ids.push(p.to_string());
                tokens.push(format!("<@&{p}>"));
            }
        }
    }

    let mut parse_arr: Vec<&str> = Vec::new();
    if parse_everyone {
        parse_arr.push("everyone");
    }

    let allowed = json!({
        "parse": parse_arr,
        "roles": role_ids,
        "users": user_ids,
    });

    (tokens.join(" "), allowed)
}

/// Builds a clean, localized EN/FR Discord Webhook JSON payload with external mentions and rich embed.
pub fn build_discord_payload(
    wh: &DiscordWebhookConfig,
    rule: &WebhookEventRule,
    ev: &DiscordDispatchEvent,
    lang: Lang,
) -> Value {
    let (content, allowed_mentions) =
        build_mention_content_and_allowed(rule.mention_target.as_deref());

    let username = wh
        .custom_username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("TwitchViewer");

    let channel_display = ev.channel_login.as_deref().unwrap_or("TwitchViewer");
    let target_url = ev.url_override.clone().or_else(|| {
        ev.channel_login
            .as_deref()
            .map(|ch| format!("https://twitch.tv/{ch}"))
    });
    let rel_time = format!("<t:{}:R>", ev.timestamp_unix);

    let mut fields: Vec<Value> = Vec::new();
    let (color, title, description) = match ev.event_type {
        WebhookEventType::GiveawayDetected => {
            let is_high_conf = matches!(
                ev.confidence,
                Some(GiveawayConfidence::ModBoost | GiveawayConfidence::PriorityKeyword)
            );
            let col = if is_high_conf {
                COLOR_GIVEAWAY_GOLD
            } else {
                COLOR_GIVEAWAY_PURPLE
            };
            let cmd = ev.command.as_deref().unwrap_or("!giveaway");
            fields.push(json!({
                "name": i18n::discord_field_command(lang),
                "value": format!("`{cmd}`"),
                "inline": true,
            }));
            if let Some(conf) = ev.confidence {
                fields.push(json!({
                    "name": i18n::discord_field_confidence(lang),
                    "value": i18n::radar_confidence_label(lang, conf),
                    "inline": true,
                }));
            }
            if let Some(users) = ev.unique_users {
                fields.push(json!({
                    "name": i18n::discord_field_users(lang),
                    "value": users.to_string(),
                    "inline": true,
                }));
            }
            let src_text = match ev.source {
                DiscordEventSource::Radar => {
                    if ev.source_tags.is_empty() {
                        "Radar".to_string()
                    } else {
                        format!("Radar · {}", ev.source_tags.join(" · "))
                    }
                }
                _ => i18n::discord_source_main(lang).to_string(),
            };
            fields.push(json!({
                "name": i18n::discord_field_source(lang),
                "value": src_text,
                "inline": true,
            }));
            fields.push(json!({
                "name": i18n::discord_field_when(lang),
                "value": rel_time,
                "inline": true,
            }));
            if let Some(ref st) = ev.stream_title {
                if !st.trim().is_empty() {
                    fields.push(json!({
                        "name": i18n::discord_field_stream_title(lang),
                        "value": truncate_discord(st, 220),
                        "inline": false,
                    }));
                }
            }
            (
                col,
                i18n::discord_title_giveaway(lang, channel_display),
                None,
            )
        }
        WebhookEventType::DropClaimed => {
            fields.push(json!({
                "name": i18n::discord_field_reward(lang),
                "value": ev.amount_label.as_deref().unwrap_or("Twitch Drop"),
                "inline": true,
            }));
            if let Some(ref game) = ev.game_name {
                fields.push(json!({
                    "name": i18n::discord_field_game(lang),
                    "value": game,
                    "inline": true,
                }));
            }
            fields.push(json!({
                "name": i18n::discord_field_when(lang),
                "value": rel_time,
                "inline": true,
            }));
            (
                COLOR_REWARD_GREEN,
                i18n::discord_title_drop(lang),
                ev.description.clone(),
            )
        }
        WebhookEventType::BonusChestClaimed
        | WebhookEventType::WatchStreak
        | WebhookEventType::RaidJoined
        | WebhookEventType::MomentClaimed => {
            let gain_type = i18n::discord_event_label(lang, ev.event_type);
            fields.push(json!({
                "name": i18n::discord_field_reward_type(lang),
                "value": gain_type,
                "inline": true,
            }));
            if let Some(ref amount) = ev.amount_label {
                fields.push(json!({
                    "name": i18n::discord_field_gain(lang),
                    "value": amount,
                    "inline": true,
                }));
            }
            if let Some(bal) = ev.balance {
                fields.push(json!({
                    "name": i18n::discord_field_balance(lang),
                    "value": format!("{bal} pts"),
                    "inline": true,
                }));
            }
            if let Some(ref src_ch) = ev.source_channel_login {
                fields.push(json!({
                    "name": i18n::discord_field_raid_route(lang),
                    "value": format!("{src_ch} → {channel_display}"),
                    "inline": true,
                }));
            }
            fields.push(json!({
                "name": i18n::discord_field_when(lang),
                "value": rel_time,
                "inline": true,
            }));
            (
                COLOR_REWARD_GREEN,
                i18n::discord_title_channel_event(lang, ev.event_type, channel_display),
                ev.description.clone(),
            )
        }
        WebhookEventType::ChannelOnline | WebhookEventType::ChannelOffline => {
            let col = if ev.event_type == WebhookEventType::ChannelOnline {
                COLOR_LIVE_BLUE
            } else {
                COLOR_OFFLINE_SLATE
            };
            if let Some(ref game) = ev.game_name {
                if !game.trim().is_empty() {
                    fields.push(json!({
                        "name": i18n::discord_field_game(lang),
                        "value": game,
                        "inline": true,
                    }));
                }
            }
            if let Some(viewers) = ev.viewer_count {
                fields.push(json!({
                    "name": i18n::discord_field_viewers(lang),
                    "value": viewers.to_string(),
                    "inline": true,
                }));
            }
            fields.push(json!({
                "name": i18n::discord_field_when(lang),
                "value": rel_time,
                "inline": true,
            }));
            if let Some(ref st) = ev.stream_title {
                if !st.trim().is_empty() {
                    fields.push(json!({
                        "name": i18n::discord_field_stream_title(lang),
                        "value": truncate_discord(st, 220),
                        "inline": false,
                    }));
                }
            }
            (
                col,
                i18n::discord_title_channel_event(lang, ev.event_type, channel_display),
                ev.description.clone(),
            )
        }
        WebhookEventType::ChatMention => {
            if let Some(ref sender) = ev.mention_sender {
                fields.push(json!({
                    "name": i18n::discord_field_sender(lang),
                    "value": sender,
                    "inline": true,
                }));
            }
            fields.push(json!({
                "name": i18n::discord_field_when(lang),
                "value": rel_time,
                "inline": true,
            }));
            if let Some(ref msg) = ev.mention_message {
                fields.push(json!({
                    "name": i18n::discord_field_message(lang),
                    "value": truncate_discord(msg, 350),
                    "inline": false,
                }));
            }
            (
                COLOR_MENTION_AMBER,
                i18n::discord_title_channel_event(lang, ev.event_type, channel_display),
                None,
            )
        }
        WebhookEventType::SystemAlert => {
            fields.push(json!({
                "name": i18n::discord_field_when(lang),
                "value": rel_time,
                "inline": true,
            }));
            (
                COLOR_SYSTEM_RED,
                ev.title_override
                    .clone()
                    .unwrap_or_else(|| i18n::discord_title_system(lang)),
                ev.description.clone(),
            )
        }
    };

    let mut embed = json!({
        "title": title,
        "color": color,
        "fields": fields,
        "footer": {
            "text": "TwitchViewer"
        },
        "timestamp": Utc::now().to_rfc3339(),
    });

    if let Some(ref url) = target_url {
        embed["url"] = Value::String(url.clone());
    }
    if let Some(desc) = description {
        if !desc.trim().is_empty() {
            embed["description"] = Value::String(truncate_discord(&desc, 500));
        }
    }

    let mut payload = json!({
        "username": username,
        "allowed_mentions": allowed_mentions,
        "embeds": [embed],
    });

    if !content.is_empty() {
        payload["content"] = Value::String(content);
    }

    payload
}

/// Sends a synchronous test embed to validate URL, permissions, and role mention formatting.
pub async fn send_test_webhook(
    http: &Client,
    wh: &DiscordWebhookConfig,
    lang: Lang,
) -> AppResult<DiscordTestResult> {
    if !is_valid_discord_webhook_url(&wh.webhook_url) {
        return Err(AppError::InvalidConfig(i18n::err_discord_invalid_url(lang)));
    }

    // Pick first configured mention_target so the user can visually verify their role ping
    let sample_mention = wh
        .events
        .iter()
        .find_map(|r| {
            r.mention_target
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .map(String::from);

    let rule = WebhookEventRule {
        event_type: WebhookEventType::SystemAlert,
        mention_target: sample_mention,
    };

    let mut ev = DiscordDispatchEvent::new(
        WebhookEventType::SystemAlert,
        DiscordEventSource::System,
    );
    ev.title_override = Some(i18n::discord_test_title(lang, &wh.name));
    ev.description = Some(i18n::discord_test_desc(lang, wh.events.len()));
    ev.url_override = Some("https://github.com/sonny3828/TwitchViewer".to_string());

    let payload = build_discord_payload(wh, &rule, &ev, lang);
    let status = post_webhook_with_retry(http, &wh.webhook_url, &payload).await?;

    Ok(DiscordTestResult {
        status_code: status,
        message: i18n::discord_test_ok(lang, status),
    })
}

/// Posts a JSON payload to Discord with automatic HTTP 429 `retry_after` handling (up to 3 tries).
async fn post_webhook_with_retry(
    http: &Client,
    webhook_url: &str,
    payload: &Value,
) -> AppResult<u16> {
    let max_attempts = 3u32;

    for attempt in 0..max_attempts {
        let resp = http
            .post(webhook_url.trim())
            .json(payload)
            .send()
            .await?;

        let status = resp.status();
        if status.is_success() {
            return Ok(status.as_u16());
        }

        if status == StatusCode::TOO_MANY_REQUESTS && attempt + 1 < max_attempts {
            let header_retry = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<f64>().ok());
            let body_json = resp.json::<Value>().await.ok();
            let json_retry = body_json
                .as_ref()
                .and_then(|v| v.get("retry_after"))
                .and_then(Value::as_f64);

            let wait_secs = json_retry.or(header_retry).unwrap_or(2.0).clamp(0.5, 30.0);
            let wait_ms = (wait_secs * 1000.0) as u64 + 150;
            tracing::warn!(
                "Discord webhook rate-limited (429), sleeping {}ms before retry {}/{}",
                wait_ms,
                attempt + 2,
                max_attempts
            );
            tokio::time::sleep(Duration::from_millis(wait_ms)).await;
            continue;
        }

        let err_body = resp.text().await.unwrap_or_default();
        let detail = serde_json::from_str::<Value>(&err_body)
            .ok()
            .and_then(|v| v.get("message").and_then(Value::as_str).map(String::from))
            .unwrap_or_else(|| truncate_discord(&err_body, 160));
        return Err(AppError::System(format!(
            "Discord HTTP {}: {}",
            status.as_u16(),
            detail
        )));
    }

    Err(AppError::System("Discord webhook retry limit reached".to_string()))
}

fn truncate_discord(s: &str, max_chars: usize) -> String {
    let trimmed = s.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_discord_webhook_urls_strictly() {
        assert!(is_valid_discord_webhook_url(
            "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz123456"
        ));
        assert!(is_valid_discord_webhook_url(
            "https://discordapp.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz123456"
        ));
        assert!(!is_valid_discord_webhook_url("http://discord.com/api/webhooks/123/abc"));
        assert!(!is_valid_discord_webhook_url("https://example.com/api/webhooks/123/abcdefghijklmnop"));
        assert!(!is_valid_discord_webhook_url("https://discord.com/api/webhooks/notdigits/abcdefghijklmnop"));
    }

    #[test]
    fn formats_role_ids_and_mentions_outside_embed() {
        let (content, allowed) =
            build_mention_content_and_allowed(Some("123456789012345678, @here, <@987654321098765432>"));
        assert_eq!(
            content,
            "<@&123456789012345678> @here <@987654321098765432>"
        );
        assert_eq!(allowed["parse"], json!(["everyone"]));
        assert_eq!(allowed["roles"], json!(["123456789012345678"]));
        assert_eq!(allowed["users"], json!(["987654321098765432"]));
    }

    #[test]
    fn detects_whole_word_chat_mentions_only() {
        assert!(detect_chat_mention("Congrats @Sonny3828 you won!", "sonny3828", "nightbot"));
        assert!(detect_chat_mention("sonny3828 won the giveaway!", "sonny3828", "streamelements"));
        assert!(!detect_chat_mention("Hello sonny382899!", "sonny3828", "alice"));
        assert!(!detect_chat_mention("I am sonny3828", "sonny3828", "sonny3828"));
        assert!(!detect_chat_mention("contact@sonny3828.com", "sonny3828", "alice"));
    }

    #[test]
    fn routes_webhooks_by_source_and_tags() {
        let wh_sot = DiscordWebhookConfig {
            id: "wh1".into(),
            name: "#giveaways-sot".into(),
            webhook_url: "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz123456".into(),
            enabled: true,
            custom_username: None,
            events: vec![WebhookEventRule {
                event_type: WebhookEventType::GiveawayDetected,
                mention_target: Some("111222333444555666".into()),
            }],
            source_filter: WebhookSourceFilter::RadarOnly,
            tag_filters: vec!["SOT".into()],
        };

        let mut ev_match = DiscordDispatchEvent::new(
            WebhookEventType::GiveawayDetected,
            DiscordEventSource::Radar,
        );
        ev_match.source_tags = vec!["sot".into()];
        assert!(webhook_matches_event(&wh_sot, &ev_match).is_some());

        let mut ev_wrong_source = ev_match.clone();
        ev_wrong_source.source = DiscordEventSource::MainChannel;
        assert!(webhook_matches_event(&wh_sot, &ev_wrong_source).is_none());

        let mut ev_wrong_tag = ev_match.clone();
        ev_wrong_tag.source_tags = vec!["Valorant".into()];
        assert!(webhook_matches_event(&wh_sot, &ev_wrong_tag).is_none());
    }
}
