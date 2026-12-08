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
    DiscordWebhookConfig, WebhookEmbedFieldTemplate, WebhookEventRule, WebhookEventTemplate,
    WebhookEventType, WebhookLanguage, WebhookSourceFilter,
};
use crate::models::state::AppState;

const MIN_SPACING_PER_WEBHOOK_MS: u64 = 500;
const DEDUP_COOLDOWN_SECS: u64 = 30;

// Default Discord embed colors (HEX)
const HEX_GIVEAWAY_PURPLE: &str = "#9146FF";
const HEX_REWARD_GREEN: &str = "#10B981";
const HEX_LIVE_BLUE: &str = "#3B82F6";
const HEX_OFFLINE_SLATE: &str = "#64748B";
const HEX_MENTION_AMBER: &str = "#F59E0B";
const HEX_SYSTEM_RED: &str = "#EF4444";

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
    pub avatar_url: Option<String>,
    pub thumbnail_url: Option<String>,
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
            avatar_url: None,
            thumbnail_url: None,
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

/// Resolves the effective message language for a given webhook (`En` by default).
pub fn resolve_webhook_lang(wh_lang: WebhookLanguage, app_lang: Lang) -> Lang {
    match wh_lang {
        WebhookLanguage::En => Lang::En,
        WebhookLanguage::Fr => Lang::Fr,
        WebhookLanguage::App => app_lang,
    }
}

/// Returns the default preset template for a given event type and language.
/// English (`Lang::En`) is the default across all new webhooks and Reset-to-Default actions.
pub fn default_event_template(event_type: WebhookEventType, lang: Lang) -> WebhookEventTemplate {
    let f = |name: &str, value: &str, inline: bool| WebhookEmbedFieldTemplate {
        name: name.to_string(),
        value: value.to_string(),
        inline,
    };

    match (event_type, lang) {
        // 1. Giveaway Detected
        (WebhookEventType::GiveawayDetected, Lang::En) => WebhookEventTemplate {
            content_template: "{mention} Giveaway active on **{channel}** — type `{keyword}` in chat!".into(),
            use_embed: true,
            embed_title: "Giveaway Detected — {channel}".into(),
            embed_url_enabled: true,
            embed_description: "{title}".into(),
            embed_color: HEX_GIVEAWAY_PURPLE.into(),
            embed_show_author: true,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Command", "`{keyword}`", true),
                f("Confidence", "{confidence}", true),
                f("Game", "{game}", true),
                f("Time", "{timestamp}", true),
            ],
        },
        (WebhookEventType::GiveawayDetected, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention} Giveaway actif sur **{channel}** — tape `{keyword}` dans le chat !".into(),
            use_embed: true,
            embed_title: "Giveaway détecté — {channel}".into(),
            embed_url_enabled: true,
            embed_description: "{title}".into(),
            embed_color: HEX_GIVEAWAY_PURPLE.into(),
            embed_show_author: true,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Commande", "`{keyword}`", true),
                f("Fiabilité", "{confidence}", true),
                f("Jeu", "{game}", true),
                f("Heure", "{timestamp}", true),
            ],
        },

        // 1b. Giveaway Joined (auto-sent)
        (WebhookEventType::GiveawayJoined, Lang::En) => WebhookEventTemplate {
            content_template: "{mention} Entered giveaway on **{channel}** with `{keyword}`!".into(),
            use_embed: true,
            embed_title: "Giveaway Entered — {channel}".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Command", "`{keyword}`", true),
                f("Time", "{timestamp}", true),
            ],
        },
        (WebhookEventType::GiveawayJoined, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention} Participation au giveaway sur **{channel}** avec `{keyword}` !".into(),
            use_embed: true,
            embed_title: "Participation au giveaway — {channel}".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Commande", "`{keyword}`", true),
                f("Heure", "{timestamp}", true),
            ],
        },

        // 1c. Giveaway Won (chat win mention)
        (WebhookEventType::GiveawayWon, Lang::En) => WebhookEventTemplate {
            content_template: "{mention} Giveaway win detected on **{channel}**!".into(),
            use_embed: true,
            embed_title: "Giveaway Won — {channel}".into(),
            embed_url_enabled: true,
            embed_description: "{message}".into(),
            embed_color: HEX_MENTION_AMBER.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Announced by", "{author}", true),
                f("Time", "{timestamp}", true),
            ],
        },
        (WebhookEventType::GiveawayWon, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention} Gain de giveaway détecté sur **{channel}** !".into(),
            use_embed: true,
            embed_title: "Giveaway gagné — {channel}".into(),
            embed_url_enabled: true,
            embed_description: "{message}".into(),
            embed_color: HEX_MENTION_AMBER.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Annoncé par", "{author}", true),
                f("Heure", "{timestamp}", true),
            ],
        },

        // 2. Drop Claimed
        (WebhookEventType::DropClaimed, Lang::En) => WebhookEventTemplate {
            content_template: "{mention} Drop claimed: **{drop_name}**!".into(),
            use_embed: true,
            embed_title: "Drop Claimed — {drop_name}".into(),
            embed_url_enabled: true,
            embed_description: "Campaign: {campaign_name}".into(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: false,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Reward", "{drop_name}", true),
                f("Game", "{game}", true),
                f("Time", "{timestamp}", true),
            ],
        },
        (WebhookEventType::DropClaimed, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention} Drop réclamé : **{drop_name}** !".into(),
            use_embed: true,
            embed_title: "Drop réclamé — {drop_name}".into(),
            embed_url_enabled: true,
            embed_description: "Campagne : {campaign_name}".into(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: false,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Récompense", "{drop_name}", true),
                f("Jeu", "{game}", true),
                f("Heure", "{timestamp}", true),
            ],
        },

        // 3. Bonus Chest Claimed
        (WebhookEventType::BonusChestClaimed, Lang::En) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "Bonus Chest Claimed — {channel}".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Points", "{points}", true),
                f("Balance", "{total_points}", true),
                f("Time", "{timestamp}", true),
            ],
        },
        (WebhookEventType::BonusChestClaimed, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "Coffre bonus réclamé — {channel}".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Points", "{points}", true),
                f("Solde", "{total_points}", true),
                f("Heure", "{timestamp}", true),
            ],
        },

        // 4. Watch Streak
        (WebhookEventType::WatchStreak, Lang::En) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "Watch Streak Validated — {channel}".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Points", "{points}", true),
                f("Balance", "{total_points}", true),
                f("Time", "{timestamp}", true),
            ],
        },
        (WebhookEventType::WatchStreak, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "Watch Streak validée — {channel}".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Points", "{points}", true),
                f("Solde", "{total_points}", true),
                f("Heure", "{timestamp}", true),
            ],
        },

        // 5. Raid Joined
        (WebhookEventType::RaidJoined, Lang::En) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "Raid Joined — {raid_target}".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Raid Target", "{raid_target}", true),
                f("Points", "{points}", true),
                f("Time", "{timestamp}", true),
            ],
        },
        (WebhookEventType::RaidJoined, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "Raid rejoint — {raid_target}".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Cible du raid", "{raid_target}", true),
                f("Points", "{points}", true),
                f("Heure", "{timestamp}", true),
            ],
        },

        // 6. Moment Claimed
        (WebhookEventType::MomentClaimed, Lang::En) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "Moment Claimed — {channel}".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Channel", "{channel}", true),
                f("Time", "{timestamp}", true),
            ],
        },
        (WebhookEventType::MomentClaimed, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "Moment réclamé — {channel}".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_REWARD_GREEN.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Chaîne", "{channel}", true),
                f("Heure", "{timestamp}", true),
            ],
        },

        // 7. Channel Online
        (WebhookEventType::ChannelOnline, Lang::En) => WebhookEventTemplate {
            content_template: "{mention} **{channel}** is now live!".into(),
            use_embed: true,
            embed_title: "{channel} is Live".into(),
            embed_url_enabled: true,
            embed_description: "{title}".into(),
            embed_color: HEX_LIVE_BLUE.into(),
            embed_show_author: true,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Game", "{game}", true),
                f("Viewers", "{viewers}", true),
                f("Started", "{timestamp}", true),
            ],
        },
        (WebhookEventType::ChannelOnline, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention} **{channel}** vient de passer en direct !".into(),
            use_embed: true,
            embed_title: "{channel} est en direct".into(),
            embed_url_enabled: true,
            embed_description: "{title}".into(),
            embed_color: HEX_LIVE_BLUE.into(),
            embed_show_author: true,
            embed_show_thumbnail: true,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Jeu", "{game}", true),
                f("Viewers", "{viewers}", true),
                f("Début", "{timestamp}", true),
            ],
        },

        // 8. Channel Offline
        (WebhookEventType::ChannelOffline, Lang::En) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "{channel} went Offline".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_OFFLINE_SLATE.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![f("Time", "{timestamp}", true)],
        },
        (WebhookEventType::ChannelOffline, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "{channel} est passé hors ligne".into(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: HEX_OFFLINE_SLATE.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![f("Heure", "{timestamp}", true)],
        },

        // 9. Chat Mention
        (WebhookEventType::ChatMention, Lang::En) => WebhookEventTemplate {
            content_template: "{mention} Mentioned by **{author}** on **{channel}**".into(),
            use_embed: true,
            embed_title: "Chat Mention — {channel}".into(),
            embed_url_enabled: true,
            embed_description: "{message}".into(),
            embed_color: HEX_MENTION_AMBER.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Author", "{author}", true),
                f("Time", "{timestamp}", true),
            ],
        },
        (WebhookEventType::ChatMention, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention} Mentionné par **{author}** sur **{channel}**".into(),
            use_embed: true,
            embed_title: "Mention dans le chat — {channel}".into(),
            embed_url_enabled: true,
            embed_description: "{message}".into(),
            embed_color: HEX_MENTION_AMBER.into(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![
                f("Auteur", "{author}", true),
                f("Heure", "{timestamp}", true),
            ],
        },

        // 10. System Alert
        (WebhookEventType::SystemAlert, Lang::En) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "{title}".into(),
            embed_url_enabled: true,
            embed_description: "{message}".into(),
            embed_color: HEX_SYSTEM_RED.into(),
            embed_show_author: false,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![f("Time", "{timestamp}", true)],
        },
        (WebhookEventType::SystemAlert, Lang::Fr) => WebhookEventTemplate {
            content_template: "{mention}".into(),
            use_embed: true,
            embed_title: "{title}".into(),
            embed_url_enabled: true,
            embed_description: "{message}".into(),
            embed_color: HEX_SYSTEM_RED.into(),
            embed_show_author: false,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".into(),
            embed_timestamp: true,
            embed_fields: vec![f("Heure", "{timestamp}", true)],
        },
    }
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

        let left_ok = if start == 0 {
            true
        } else {
            let prev = bytes[start - 1];
            if prev == b'@' {
                start == 1 || !is_twitch_ident_byte(bytes[start - 2])
            } else {
                !is_twitch_ident_byte(prev)
            }
        };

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

        while let Some(mut ev) = rx.recv().await {
            let now = Instant::now();
            if dedup_map.len() > 256 {
                dedup_map.retain(|_, &mut exp| now < exp);
            }

            let (webhooks, channels_cfg, http, app_lang) = {
                let state = app_init.state::<AppState>();
                let cfg = state.config.read().await;
                (
                    cfg.discord_webhooks.clone(),
                    cfg.channels.clone(),
                    state.http.clone(),
                    state.lang(),
                )
            };

            if webhooks.is_empty() {
                continue;
            }

            // Enrich `avatar_url` automatically from configured channels when absent
            if ev.avatar_url.is_none() {
                if let Some(ref login) = ev.channel_login {
                    ev.avatar_url = channels_cfg
                        .iter()
                        .find(|c| c.login.eq_ignore_ascii_case(login))
                        .and_then(|c| c.avatar_url.clone());
                }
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

                let payload = build_discord_payload(wh, rule, &ev, app_lang);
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

/// Formats `mention_target` into an external Discord mention string and matching `allowed_mentions` object.
pub fn build_mention_content_and_allowed(mention_target: Option<&str>) -> (String, Value) {
    let raw = mention_target.unwrap_or_default().trim();
    if raw.is_empty() {
        return (String::new(), json!({ "parse": [] }));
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

/// Parses a `#RRGGBB` or `RRGGBB` hex color string into Discord's integer color value.
pub fn parse_hex_color(raw: &str, fallback: u32) -> u32 {
    let clean = raw.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let Ok(v) = u32::from_str_radix(clean, 16) {
            return v;
        }
    }
    fallback
}

/// Builds the full placeholder substitution map for a Discord event.
pub fn build_placeholder_map(
    ev: &DiscordDispatchEvent,
    mention_text: &str,
    lang: Lang,
) -> HashMap<&'static str, String> {
    let mut vars: HashMap<&'static str, String> = HashMap::with_capacity(20);

    let channel = ev.channel_login.clone().unwrap_or_default();
    let channel_url = ev
        .url_override
        .clone()
        .or_else(|| {
            if channel.is_empty() {
                None
            } else {
                Some(format!("https://twitch.tv/{channel}"))
            }
        })
        .unwrap_or_default();
    let avatar_url = ev.avatar_url.clone().unwrap_or_default();
    let game = ev
        .game_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .unwrap_or_else(|| match (ev.event_type, lang) {
            (WebhookEventType::DropClaimed, Lang::En) => "Twitch".to_string(),
            (WebhookEventType::DropClaimed, Lang::Fr) => "Événement Twitch".to_string(),
            (_, Lang::En) => "None".to_string(),
            (_, Lang::Fr) => "Aucun".to_string(),
        });

    let title = ev
        .title_override
        .as_deref()
        .or(ev.stream_title.as_deref())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let viewers = ev
        .viewer_count
        .map(|v| v.to_string())
        .unwrap_or_default();

    let source = match ev.source {
        DiscordEventSource::Radar => {
            if ev.source_tags.is_empty() {
                "Radar".to_string()
            } else {
                format!("Radar · {}", ev.source_tags.join(" · "))
            }
        }
        DiscordEventSource::System => "System".to_string(),
        DiscordEventSource::MainChannel => match lang {
            Lang::En => "Main channel".to_string(),
            Lang::Fr => "Chaîne principale".to_string(),
        },
    };

    let timestamp = format!("<t:{}:R>", ev.timestamp_unix);

    // Event-specific variables
    let keyword = ev.command.clone().unwrap_or_default();
    let confidence = ev
        .confidence
        .map(|c| match (lang, c) {
            (Lang::En, GiveawayConfidence::Command) => "Command".to_string(),
            (Lang::En, GiveawayConfidence::ModBoost) => "Mod/Bot announcement".to_string(),
            (Lang::En, GiveawayConfidence::PriorityKeyword) => "Priority keyword".to_string(),
            (Lang::En, GiveawayConfidence::PlainWord) => "Keyword".to_string(),
            (Lang::Fr, GiveawayConfidence::Command) => "Commande".to_string(),
            (Lang::Fr, GiveawayConfidence::ModBoost) => "Annonce Mod/Bot".to_string(),
            (Lang::Fr, GiveawayConfidence::PriorityKeyword) => "Mot-clé prioritaire".to_string(),
            (Lang::Fr, GiveawayConfidence::PlainWord) => "Mot-clé".to_string(),
        })
        .unwrap_or_default();

    let author = ev.mention_sender.clone().unwrap_or_default();
    let message = ev
        .mention_message
        .as_deref()
        .or(ev.description.as_deref())
        .map(str::trim)
        .unwrap_or_default()
        .to_string();

    let points = ev.amount_label.clone().unwrap_or_default();
    let total_points = ev
        .balance
        .map(|b| format!("{b} pts"))
        .unwrap_or_default();
    let raid_target = if ev.event_type == WebhookEventType::RaidJoined {
        channel.clone()
    } else {
        String::new()
    };

    let drop_name = if ev.event_type == WebhookEventType::DropClaimed {
        ev.amount_label
            .clone()
            .unwrap_or_else(|| "Twitch Drop".to_string())
    } else {
        String::new()
    };
    let campaign_name = if ev.event_type == WebhookEventType::DropClaimed {
        ev.description.clone().unwrap_or_default()
    } else {
        String::new()
    };

    vars.insert("{mention}", mention_text.to_string());
    vars.insert("{channel}", channel);
    vars.insert("{channel_url}", channel_url);
    vars.insert("{avatar_url}", avatar_url);
    vars.insert("{game}", game);
    vars.insert("{title}", title);
    vars.insert("{viewers}", viewers);
    vars.insert("{source}", source);
    vars.insert("{timestamp}", timestamp);
    vars.insert("{keyword}", keyword);
    vars.insert("{confidence}", confidence);
    vars.insert("{author}", author);
    vars.insert("{message}", message);
    vars.insert("{points}", points);
    vars.insert("{total_points}", total_points);
    vars.insert("{raid_target}", raid_target);
    vars.insert("{drop_name}", drop_name);
    vars.insert("{campaign_name}", campaign_name);
    vars
}

/// Replaces all `{variable}` placeholders and cleans up blank/orphaned lines and double spaces.
pub fn render_template_text(template: &str, vars: &HashMap<&'static str, String>) -> String {
    let mut rendered = template.to_string();
    for (key, val) in vars {
        if rendered.contains(key) {
            rendered = rendered.replace(key, val);
        }
    }

    // Remove empty/whitespace-only lines and trim leading/trailing spaces on each line
    let cleaned_lines: Vec<String> = rendered
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            // Collapse leading double spaces caused by an empty `{mention}` at start of line
            let mut out = String::with_capacity(trimmed.len());
            let mut prev_space = false;
            for ch in trimmed.chars() {
                if ch == ' ' {
                    if !prev_space {
                        out.push(ch);
                    }
                    prev_space = true;
                } else {
                    prev_space = false;
                    out.push(ch);
                }
            }
            out
        })
        .filter(|line| !line.is_empty())
        .collect();

    cleaned_lines.join("\n")
}

fn is_meaningful_field_value(rendered: &str) -> bool {
    let t = rendered.trim();
    if t.is_empty() {
        return false;
    }
    // Reject values that became empty inline code blocks like `` or ```` after placeholder substitution
    let stripped = t.trim_matches('`').trim();
    !stripped.is_empty()
}

/// Builds a clean, Discord-API-safe JSON payload from the webhook's language, custom template
/// (or default English/French preset), mention rules, and dynamic placeholders.
pub fn build_discord_payload(
    wh: &DiscordWebhookConfig,
    rule: &WebhookEventRule,
    ev: &DiscordDispatchEvent,
    app_lang: Lang,
) -> Value {
    let effective_lang = resolve_webhook_lang(wh.language, app_lang);
    let tpl = rule
        .template
        .clone()
        .unwrap_or_else(|| default_event_template(ev.event_type, effective_lang));

    let (mention_str, allowed_mentions) =
        build_mention_content_and_allowed(rule.mention_target.as_deref());

    let vars = build_placeholder_map(ev, &mention_str, effective_lang);

    let username = wh
        .custom_username
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("TwitchViewer");

    let mut content = render_template_text(&tpl.content_template, &vars);
    // If content_template was left empty but a ping is configured, still deliver the ping in `content`
    if content.is_empty() && !mention_str.is_empty() {
        content = mention_str.clone();
    }
    content = truncate_discord(&content, 2000);

    let mut payload = json!({
        "username": username,
        "allowed_mentions": allowed_mentions,
    });

    if tpl.use_embed {
        let default_color = match ev.event_type {
            WebhookEventType::GiveawayDetected => 0x9146FF,
            WebhookEventType::GiveawayJoined
            | WebhookEventType::DropClaimed
            | WebhookEventType::BonusChestClaimed
            | WebhookEventType::WatchStreak
            | WebhookEventType::RaidJoined
            | WebhookEventType::MomentClaimed => 0x10B981,
            WebhookEventType::ChannelOnline => 0x3B82F6,
            WebhookEventType::ChannelOffline => 0x64748B,
            WebhookEventType::GiveawayWon | WebhookEventType::ChatMention => 0xF59E0B,
            WebhookEventType::SystemAlert => 0xEF4444,
        };
        let color = parse_hex_color(&tpl.embed_color, default_color);

        let mut embed = serde_json::Map::new();
        embed.insert("color".to_string(), Value::Number(color.into()));

        let rendered_title = truncate_discord(&render_template_text(&tpl.embed_title, &vars), 256);
        if !rendered_title.is_empty() {
            embed.insert("title".to_string(), Value::String(rendered_title));
        }

        if tpl.embed_url_enabled {
            let url = vars.get("{channel_url}").map(String::as_str).unwrap_or("");
            if url.starts_with("https://") || url.starts_with("http://") {
                embed.insert("url".to_string(), Value::String(url.to_string()));
            }
        }

        let rendered_desc =
            truncate_discord(&render_template_text(&tpl.embed_description, &vars), 4000);
        if !rendered_desc.is_empty() {
            embed.insert("description".to_string(), Value::String(rendered_desc));
        }

        if tpl.embed_show_author {
            let author_name = ev
                .channel_login
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or("TwitchViewer");
            let mut author_obj = serde_json::Map::new();
            author_obj.insert("name".to_string(), Value::String(author_name.to_string()));
            if let Some(ch_url) = vars
                .get("{channel_url}")
                .filter(|u| u.starts_with("https://"))
            {
                author_obj.insert("url".to_string(), Value::String(ch_url.clone()));
            }
            if let Some(ref avatar) = ev.avatar_url {
                if avatar.starts_with("https://") {
                    author_obj.insert("icon_url".to_string(), Value::String(avatar.clone()));
                }
            }
            embed.insert("author".to_string(), Value::Object(author_obj));
        }

        if tpl.embed_show_thumbnail {
            let thumb = ev
                .thumbnail_url
                .as_deref()
                .or(ev.avatar_url.as_deref())
                .filter(|u| u.starts_with("https://"));
            if let Some(thumb_url) = thumb {
                embed.insert("thumbnail".to_string(), json!({ "url": thumb_url }));
            }
        }

        let mut rendered_fields: Vec<Value> = Vec::new();
        for fld in tpl.embed_fields.iter().take(25) {
            let fname = truncate_discord(&render_template_text(&fld.name, &vars), 256);
            let fval = truncate_discord(&render_template_text(&fld.value, &vars), 1024);
            if !fname.is_empty() && is_meaningful_field_value(&fval) {
                rendered_fields.push(json!({
                    "name": fname,
                    "value": fval,
                    "inline": fld.inline,
                }));
            }
        }
        if !rendered_fields.is_empty() {
            embed.insert("fields".to_string(), Value::Array(rendered_fields));
        }

        let rendered_footer =
            truncate_discord(&render_template_text(&tpl.embed_footer, &vars), 2048);
        if !rendered_footer.is_empty() {
            embed.insert("footer".to_string(), json!({ "text": rendered_footer }));
        }

        if tpl.embed_timestamp {
            embed.insert("timestamp".to_string(), Value::String(Utc::now().to_rfc3339()));
        }

        // Guard against an empty embed object (Discord rejects embeds with neither title/desc/fields/author/footer)
        let has_visible_embed_content = embed.contains_key("title")
            || embed.contains_key("description")
            || embed.contains_key("fields")
            || embed.contains_key("author")
            || embed.contains_key("footer");
        if has_visible_embed_content {
            payload["embeds"] = Value::Array(vec![Value::Object(embed)]);
        }
    }

    // Discord requires at least `content` or `embeds` to be non-empty
    if content.is_empty() && payload.get("embeds").is_none() {
        let fallback = render_template_text(&tpl.embed_title, &vars);
        content = if fallback.is_empty() {
            "TwitchViewer notification".to_string()
        } else {
            truncate_discord(&fallback, 2000)
        };
    }

    if !content.is_empty() {
        payload["content"] = Value::String(content);
    }

    payload
}

/// Builds a realistic sample event for testing any event type's template directly on Discord.
pub fn build_sample_test_event(
    event_type: WebhookEventType,
    wh_name: &str,
    lang: Lang,
) -> DiscordDispatchEvent {
    let mut ev = DiscordDispatchEvent::new(
        event_type,
        match event_type {
            WebhookEventType::SystemAlert => DiscordEventSource::System,
            _ => DiscordEventSource::MainChannel,
        },
    );
    ev.channel_login = Some("twitch_streamer".to_string());
    ev.game_name = Some("Sea of Thieves".to_string());
    ev.stream_title = Some("Drops Enabled! Community Event & Giveaways".to_string());
    ev.viewer_count = Some(1420);
    ev.avatar_url = Some(
        "https://static-cdn.jtvnw.net/user-default-pictures-uv/cdd517fe-def4-11e9-948e-784f43822e80-profile_image-70x70.png"
            .to_string(),
    );

    match event_type {
        WebhookEventType::GiveawayDetected => {
            ev.command = Some("!giveaway".to_string());
            ev.confidence = Some(GiveawayConfidence::ModBoost);
            ev.unique_users = Some(14);
            ev.mention_sender = Some("Nightbot".to_string());
            ev.mention_message = Some("Type !giveaway in chat to enter the raffle!".to_string());
        }
        WebhookEventType::GiveawayJoined => {
            ev.command = Some("!giveaway".to_string());
        }
        WebhookEventType::GiveawayWon => {
            ev.mention_sender = Some("StreamElements".to_string());
            ev.mention_message = Some("Congrats @YourUsername, you won the giveaway!".to_string());
        }
        WebhookEventType::DropClaimed => {
            ev.amount_label = Some("Obsidian Capstan".to_string());
            ev.description = Some("Season Community Drops".to_string());
            ev.url_override = Some("https://www.twitch.tv/drops/inventory".to_string());
        }
        WebhookEventType::BonusChestClaimed => {
            ev.amount_label = Some("+50 pts".to_string());
            ev.balance = Some(12450);
        }
        WebhookEventType::WatchStreak => {
            ev.amount_label = Some("+350 pts".to_string());
            ev.balance = Some(12800);
        }
        WebhookEventType::RaidJoined => {
            ev.source_channel_login = Some("friendly_host".to_string());
            ev.amount_label = Some("+250 pts".to_string());
            ev.balance = Some(13050);
        }
        WebhookEventType::MomentClaimed => {
            ev.amount_label = Some("Community Moment".to_string());
        }
        WebhookEventType::ChannelOnline | WebhookEventType::ChannelOffline => {}
        WebhookEventType::ChatMention => {
            ev.mention_sender = Some("StreamElements".to_string());
            ev.mention_message = Some("Congrats @YourUsername, you won the giveaway!".to_string());
        }
        WebhookEventType::SystemAlert => {
            ev.title_override = Some(i18n::discord_test_title(lang, wh_name));
            ev.description = Some(i18n::discord_test_desc(lang, 1));
            ev.url_override = Some("https://github.com/sonny3828/TwitchViewer".to_string());
        }
    }

    ev
}

/// Sends a synchronous test message using the webhook's exact configured template & language.
pub async fn send_test_webhook(
    http: &Client,
    wh: &DiscordWebhookConfig,
    event_type: Option<WebhookEventType>,
    app_lang: Lang,
) -> AppResult<DiscordTestResult> {
    if !is_valid_discord_webhook_url(&wh.webhook_url) {
        return Err(AppError::InvalidConfig(i18n::err_discord_invalid_url(app_lang)));
    }

    let effective_lang = resolve_webhook_lang(wh.language, app_lang);

    let chosen_rule = if let Some(ev_type) = event_type {
        wh.events
            .iter()
            .find(|r| r.event_type == ev_type)
            .cloned()
            .unwrap_or(WebhookEventRule {
                event_type: ev_type,
                mention_target: None,
                template: None,
            })
    } else if let Some(first_rule) = wh.events.first() {
        first_rule.clone()
    } else {
        WebhookEventRule {
            event_type: WebhookEventType::SystemAlert,
            mention_target: None,
            template: None,
        }
    };

    let sample_ev = build_sample_test_event(chosen_rule.event_type, &wh.name, effective_lang);
    let payload = build_discord_payload(wh, &chosen_rule, &sample_ev, app_lang);
    let status = post_webhook_with_retry(http, &wh.webhook_url, &payload).await?;

    Ok(DiscordTestResult {
        status_code: status,
        message: i18n::discord_test_ok(app_lang, status),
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

    Err(AppError::System(
        "Discord webhook retry limit reached".to_string(),
    ))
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
        assert!(!is_valid_discord_webhook_url(
            "http://discord.com/api/webhooks/123/abc"
        ));
        assert!(!is_valid_discord_webhook_url(
            "https://example.com/api/webhooks/123/abcdefghijklmnop"
        ));
        assert!(!is_valid_discord_webhook_url(
            "https://discord.com/api/webhooks/notdigits/abcdefghijklmnop"
        ));
    }

    #[test]
    fn formats_role_ids_and_mentions_outside_embed() {
        let (content, allowed) = build_mention_content_and_allowed(Some(
            "123456789012345678, @here, <@987654321098765432>",
        ));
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
        assert!(detect_chat_mention(
            "Congrats @Sonny3828 you won!",
            "sonny3828",
            "nightbot"
        ));
        assert!(detect_chat_mention(
            "sonny3828 won the giveaway!",
            "sonny3828",
            "streamelements"
        ));
        assert!(!detect_chat_mention(
            "Hello sonny382899!",
            "sonny3828",
            "alice"
        ));
        assert!(!detect_chat_mention(
            "I am sonny3828",
            "sonny3828",
            "sonny3828"
        ));
        assert!(!detect_chat_mention(
            "contact@sonny3828.com",
            "sonny3828",
            "alice"
        ));
    }

    #[test]
    fn routes_webhooks_by_source_and_tags() {
        let wh_sot = DiscordWebhookConfig {
            id: "wh1".into(),
            name: "#giveaways-sot".into(),
            webhook_url: "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz123456".into(),
            enabled: true,
            language: WebhookLanguage::En,
            custom_username: None,
            events: vec![WebhookEventRule {
                event_type: WebhookEventType::GiveawayDetected,
                mention_target: Some("111222333444555666".into()),
                template: None,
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

    #[test]
    fn defaults_to_english_and_strips_empty_fields_after_substitution() {
        let wh = DiscordWebhookConfig {
            id: "wh-en".into(),
            name: "#alerts".into(),
            webhook_url: "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz123456".into(),
            enabled: true,
            language: WebhookLanguage::default(), // En!
            custom_username: Some("AlertBot".into()),
            events: vec![WebhookEventRule {
                event_type: WebhookEventType::GiveawayDetected,
                mention_target: Some("123456789012345678".into()),
                template: None,
            }],
            source_filter: WebhookSourceFilter::All,
            tag_filters: vec![],
        };
        let mut ev = DiscordDispatchEvent::new(
            WebhookEventType::GiveawayDetected,
            DiscordEventSource::MainChannel,
        );
        ev.channel_login = Some("pirate_live".into());
        ev.command = Some("!obsidian".into());
        ev.confidence = Some(GiveawayConfidence::Command);
        ev.game_name = Some("Sea of Thieves".into());

        // Even if app UI is French, WebhookLanguage::En keeps webhook output in English!
        let payload = build_discord_payload(&wh, &wh.events[0], &ev, Lang::Fr);
        assert_eq!(payload["username"], "AlertBot");
        let content = payload["content"].as_str().unwrap();
        assert!(content.starts_with("<@&123456789012345678>"));
        assert!(content.contains("Giveaway active on **pirate_live**"));
        assert!(content.contains("`!obsidian`"));
        let embed = &payload["embeds"][0];
        assert_eq!(embed["title"], "Giveaway Detected — pirate_live");
        assert_eq!(embed["color"], 0x9146FF);
        assert_eq!(embed["url"], "https://twitch.tv/pirate_live");
        assert!(embed.get("description").is_none()); // empty {title} stripped cleanly!
    }

    #[test]
    fn supports_pure_text_mode_without_embed_and_custom_placeholders() {
        let mut tpl = default_event_template(WebhookEventType::DropClaimed, Lang::En);
        tpl.use_embed = false;
        tpl.content_template = "{mention} Claimed {drop_name} ({campaign_name})!".into();

        let wh = DiscordWebhookConfig {
            id: "wh-txt".into(),
            name: "#drops".into(),
            webhook_url: "https://discord.com/api/webhooks/123456789012345678/abcdefghijklmnopqrstuvwxyz123456".into(),
            enabled: true,
            language: WebhookLanguage::En,
            custom_username: None,
            events: vec![WebhookEventRule {
                event_type: WebhookEventType::DropClaimed,
                mention_target: None,
                template: Some(tpl),
            }],
            source_filter: WebhookSourceFilter::All,
            tag_filters: vec![],
        };

        let mut ev = DiscordDispatchEvent::new(
            WebhookEventType::DropClaimed,
            DiscordEventSource::MainChannel,
        );
        ev.amount_label = Some("Golden Badge".into());
        ev.description = Some("Twitch Event".into());

        let payload = build_discord_payload(&wh, &wh.events[0], &ev, Lang::En);
        assert_eq!(payload["content"], "Claimed Golden Badge (Twitch Event)!");
        assert!(payload.get("embeds").is_none());
    }
}
