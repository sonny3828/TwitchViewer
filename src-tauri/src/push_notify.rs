use base64::Engine;
use reqwest::Client;
use tauri::{AppHandle, Manager};

use crate::discord_webhook::detect_chat_mention;
use crate::error::{AppError, AppResult};
use crate::i18n::{self, Lang};
use crate::models::config::ExternalNotificationsConfig;
use crate::models::state::AppState;

/// Mobile push notification events sent via opt-in ntfy.
#[derive(Debug, Clone)]
pub enum PushNotificationEvent {
    GiveawayDetected {
        channel: String,
        command: String,
        unique_users: usize,
    },
    GiveawayJoined {
        channel: String,
        command: String,
    },
    GiveawayWon {
        channel: String,
        sender: String,
        message: String,
    },
    DropClaimed {
        benefit_name: String,
        game_name: String,
        channel: Option<String>,
    },
    Test,
}

/// Detects whether an IRC chat message mentions the authenticated user AND congratulates/announces
/// a giveaway or raffle win (supporting both English and French streamer/bot announcements).
pub fn detect_giveaway_win_message(text: &str, own_login: &str, sender: &str) -> bool {
    if !detect_chat_mention(text, own_login, sender) {
        return false;
    }
    let lower = text.to_lowercase();
    const WIN_MARKERS: &[&str] = &[
        "won the giveaway",
        "won the raffle",
        "giveaway winner",
        "raffle winner",
        "is the winner",
        "you won",
        "has won",
        "winner:",
        "winner!",
        "congrats",
        "congratulations",
        "a gagné",
        "as gagné",
        "tu as gagné",
        "gagnant",
        "gagnante",
        "remporté",
        "félicitations",
        "felicitations",
        "bravo",
    ];
    WIN_MARKERS.iter().any(|m| lower.contains(m))
}

/// Returns whether `event` is permitted by the user's ntfy event filter checkboxes.
pub fn event_matches_filters(
    cfg: &ExternalNotificationsConfig,
    event: &PushNotificationEvent,
) -> bool {
    match event {
        PushNotificationEvent::GiveawayDetected { .. } => cfg.notify_giveaway_detected,
        PushNotificationEvent::GiveawayJoined { .. } => cfg.notify_giveaway_joined,
        PushNotificationEvent::GiveawayWon { .. } => cfg.notify_giveaway_won,
        PushNotificationEvent::DropClaimed { .. } => cfg.notify_drop_claimed,
        PushNotificationEvent::Test => true,
    }
}

/// Encodes an HTTP header value using RFC 2047 UTF-8 Base64 when it contains non-ASCII characters
/// (so `reqwest` never fails on French accents like `é`, `è`, `à` while ntfy decodes them cleanly).
pub fn encode_http_header_utf8(raw: &str) -> String {
    let cleaned = raw.replace(['\r', '\n'], " ");
    if cleaned.is_ascii() {
        cleaned
    } else {
        let b64 = base64::engine::general_purpose::STANDARD.encode(cleaned.as_bytes());
        format!("=?UTF-8?B?{b64}?=")
    }
}

/// Builds the full ntfy topic URL (`https://ntfy.sh/<topic>`) after validating server URL and topic.
pub fn build_ntfy_endpoint(server_url: &str, topic: &str) -> Option<String> {
    let base = server_url.trim().trim_end_matches('/');
    let clean_topic = topic.trim().trim_start_matches('/');
    if base.is_empty() || clean_topic.is_empty() {
        return None;
    }
    let lower = base.to_ascii_lowercase();
    if !lower.starts_with("https://") && !lower.starts_with("http://") {
        return None;
    }
    Some(format!("{base}/{clean_topic}"))
}

struct RenderedPush {
    title: String,
    body: String,
    click_url: String,
    priority: &'static str,
    tags: &'static str,
}

fn render_event(lang: Lang, event: &PushNotificationEvent) -> RenderedPush {
    match event {
        PushNotificationEvent::GiveawayDetected {
            channel,
            command,
            unique_users,
        } => RenderedPush {
            title: i18n::push_giveaway_detected_title(lang, channel),
            body: i18n::push_giveaway_detected_body(lang, channel, command, *unique_users),
            click_url: format!("https://www.twitch.tv/{channel}"),
            priority: "3",
            tags: "gift,sparkles",
        },
        PushNotificationEvent::GiveawayJoined { channel, command } => RenderedPush {
            title: i18n::push_giveaway_joined_title(lang, channel),
            body: i18n::push_giveaway_joined_body(lang, channel, command),
            click_url: format!("https://www.twitch.tv/{channel}"),
            priority: "3",
            tags: "white_check_mark,gift",
        },
        PushNotificationEvent::GiveawayWon {
            channel,
            sender,
            message,
        } => {
            let trimmed: String = message.chars().take(240).collect();
            RenderedPush {
                title: i18n::push_giveaway_won_title(lang, channel),
                body: i18n::push_giveaway_won_body(lang, channel, sender, &trimmed),
                click_url: format!("https://www.twitch.tv/{channel}"),
                priority: "4",
                tags: "trophy,tada",
            }
        }
        PushNotificationEvent::DropClaimed {
            benefit_name,
            game_name,
            channel,
        } => {
            let click_url = channel
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .map(|ch| format!("https://www.twitch.tv/{ch}"))
                .unwrap_or_else(|| "https://www.twitch.tv/drops/inventory".to_string());
            RenderedPush {
                title: i18n::push_drop_claimed_title(lang, game_name),
                body: i18n::push_drop_claimed_body(lang, benefit_name, game_name),
                click_url,
                priority: "3",
                tags: "package,purple_heart",
            }
        }
        PushNotificationEvent::Test => RenderedPush {
            title: i18n::push_test_title(lang).to_string(),
            body: i18n::push_test_body(lang).to_string(),
            click_url: "https://www.twitch.tv".to_string(),
            priority: "3",
            tags: "bell,white_check_mark",
        },
    }
}

/// Non-blocking fire-and-forget mobile push dispatcher for ntfy.
/// Returns immediately with zero I/O when `ntfy_enabled` is false.
pub fn dispatch_push_notification(app: &AppHandle, event: PushNotificationEvent) {
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        let state = app_clone.state::<AppState>();
        let cfg = state.config.read().await.external_notifications.clone();
        if !cfg.ntfy_enabled {
            return;
        }
        if !event_matches_filters(&cfg, &event) {
            return;
        }
        let lang = state.lang();
        let http = state.http.clone();
        if let Err(err) = send_push_to_enabled_targets(&http, &cfg, lang, &event).await {
            tracing::warn!("[PushNotify] Dispatch error: {err}");
        }
    });
}

/// Sends a push notification to ntfy and returns a localized EN/FR confirmation
/// (used by the Settings "Test notification" button).
pub async fn send_push_to_enabled_targets(
    http: &Client,
    cfg: &ExternalNotificationsConfig,
    lang: Lang,
    event: &PushNotificationEvent,
) -> AppResult<String> {
    if !cfg.ntfy_enabled {
        return Err(AppError::InvalidConfig(
            i18n::err_push_none_enabled(lang).to_string(),
        ));
    }

    let rendered = render_event(lang, event);
    send_ntfy(http, cfg, &rendered).await?;
    Ok(i18n::push_test_success(lang, "ntfy"))
}

async fn send_ntfy(
    http: &Client,
    cfg: &ExternalNotificationsConfig,
    rendered: &RenderedPush,
) -> AppResult<()> {
    let endpoint = build_ntfy_endpoint(&cfg.ntfy_server_url, &cfg.ntfy_topic)
        .ok_or_else(|| AppError::InvalidConfig("Invalid ntfy server URL or empty topic".into()))?;

    let mut req = http
        .post(&endpoint)
        .header("Title", encode_http_header_utf8(&rendered.title))
        .header("Priority", rendered.priority)
        .header("Tags", rendered.tags)
        .header("Click", &rendered.click_url)
        .body(rendered.body.clone());

    if let Some(token) = cfg
        .ntfy_token
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        req = req.header("Authorization", format!("Bearer {token}"));
    }

    let resp = req.send().await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        return Err(AppError::Twitch(format!(
            "HTTP {status}: {}",
            text.chars().take(160).collect::<String>()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_ascii_and_utf8_ntfy_headers_cleanly() {
        assert_eq!(encode_http_header_utf8("Drop claimed"), "Drop claimed");
        let fr = encode_http_header_utf8("Drop réclamé — Twitch");
        assert!(fr.starts_with("=?UTF-8?B?"));
        assert!(fr.ends_with("?="));
        assert!(fr.is_ascii());
    }

    #[test]
    fn validates_ntfy_endpoint_cleanly() {
        assert_eq!(
            build_ntfy_endpoint("https://ntfy.sh/", "/my-topic"),
            Some("https://ntfy.sh/my-topic".to_string())
        );
        assert_eq!(build_ntfy_endpoint("https://ntfy.sh", ""), None);
        assert_eq!(build_ntfy_endpoint("ftp://ntfy.sh", "topic"), None);
    }

    #[test]
    fn detects_en_and_fr_giveaway_wins_only_when_user_mentioned() {
        assert!(detect_giveaway_win_message(
            "Congrats @nkmsonny, you won the giveaway!",
            "nkmsonny",
            "streamelements"
        ));
        assert!(detect_giveaway_win_message(
            "Bravo nkmsonny ! Tu as gagné le tirage au sort !",
            "nkmsonny",
            "wizebot"
        ));
        assert!(!detect_giveaway_win_message(
            "Congrats @someoneelse, you won the giveaway!",
            "nkmsonny",
            "streamelements"
        ));
        assert!(!detect_giveaway_win_message(
            "Hey @nkmsonny how are you?",
            "nkmsonny",
            "friend"
        ));
    }

    #[test]
    fn external_notifications_default_disabled() {
        let cfg = ExternalNotificationsConfig::default();
        assert!(!cfg.ntfy_enabled);
        assert_eq!(cfg.ntfy_server_url, "https://ntfy.sh");
        assert!(cfg.ntfy_token.is_none());
    }
}
