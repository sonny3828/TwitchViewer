use serde::{Deserialize, Serialize};

pub const CURRENT_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub schema_version: u32,
    pub system: SystemConfig,
    pub watching: WatchingConfig,
    pub giveaways: GiveawayConfig,
    pub channels: Vec<ChannelConfig>,
    pub radar: RadarConfig,
    pub discord_webhooks: Vec<DiscordWebhookConfig>,
    /// Opt-in mobile push notifications via ntfy (disabled by default).
    pub external_notifications: ExternalNotificationsConfig,
    /// Opt-in built-in lightweight HTTP Web dashboard for remote phone/browser control (disabled by default).
    pub web_ui: WebUiConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            system: SystemConfig::default(),
            watching: WatchingConfig::default(),
            giveaways: GiveawayConfig::default(),
            channels: Vec::new(),
            radar: RadarConfig::default(),
            discord_webhooks: Vec::new(),
            external_notifications: ExternalNotificationsConfig::default(),
            web_ui: WebUiConfig::default(),
        }
    }
}

/// Opt-in external mobile push notifications via ntfy (iOS / Android).
/// Strictly disabled by default (`ntfy_enabled = false`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ExternalNotificationsConfig {
    pub ntfy_enabled: bool,
    pub ntfy_server_url: String,
    pub ntfy_topic: String,
    pub ntfy_token: Option<String>,
    pub notify_giveaway_detected: bool,
    pub notify_giveaway_joined: bool,
    pub notify_giveaway_won: bool,
    pub notify_drop_claimed: bool,
}

impl Default for ExternalNotificationsConfig {
    fn default() -> Self {
        Self {
            ntfy_enabled: false,
            ntfy_server_url: "https://ntfy.sh".to_string(),
            ntfy_topic: String::new(),
            ntfy_token: None,
            notify_giveaway_detected: true,
            notify_giveaway_joined: true,
            notify_giveaway_won: true,
            notify_drop_claimed: true,
        }
    }
}

/// Opt-in built-in lightweight Web dashboard (`--web-ui` / `--web-port` / `--web-bind`).
/// Strictly disabled by default (`web_ui_enabled = false` — no port opened unless explicitly enabled).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WebUiConfig {
    pub web_ui_enabled: bool,
    pub web_ui_port: u16,
    pub web_ui_bind: String,
    pub web_ui_password: String,
}

impl Default for WebUiConfig {
    fn default() -> Self {
        Self {
            web_ui_enabled: false,
            web_ui_port: 8787,
            web_ui_bind: "127.0.0.1".to_string(),
            web_ui_password: String::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LanguageSetting {
    Auto,
    En,
    Fr,
}

impl Default for LanguageSetting {
    fn default() -> Self {
        Self::Auto
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SystemConfig {
    pub autostart: bool,
    pub start_minimized_to_tray: bool,
    pub close_to_tray: bool,
    pub language: LanguageSetting,
    /// Last application version whose Patch Notes modal was acknowledged by the user.
    pub last_seen_version: Option<String>,
    /// When enabled, emits detailed technical diagnostic logs (Spade, HLS, Hermes, Auth, IRC)
    /// into the real-time Activity Log. Disabled by default.
    pub debug_mode: bool,
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self {
            autostart: false,
            start_minimized_to_tray: false,
            close_to_tray: true,
            language: LanguageSetting::Auto,
            last_seen_version: None,
            debug_mode: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotSelectionMode {
    /// Automatically fills Slot 1 & Slot 2 with the first 2 eligible live channels in saved priority order.
    Auto,
    /// Keeps manually assigned channels locked to Slot 1 & Slot 2 while they remain live & active.
    Manual,
}

impl Default for SlotSelectionMode {
    fn default() -> Self {
        Self::Auto
    }
}

/// Strategy when BOTH Slot 1 and Slot 2 are watching live channels with active Twitch Drops.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DropsConflictPolicy {
    /// Prompt the user via an action banner to pick which slot receives Drops progress.
    Ask,
    /// Automatically prioritize Slot 1 for Drops (Slot 2 runs with `hidden: true` for channel points).
    #[serde(rename = "auto_slot_1")]
    AutoSlot1,
}

impl Default for DropsConflictPolicy {
    fn default() -> Self {
        Self::Ask
    }
}

/// 2-tier multi-channel architecture:
/// - Tier 1 (Active Watching / Spade `minute-watched`): capped at 2 concurrent streams (`slot_1` & `slot_2`).
/// - Tier 2 (Authenticated IRC Chat Presence): every active (`enabled`) channel joins IRC
///   (online and offline) for third-party bot uptime (`!myuptime`), giveaways, and raids.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchingConfig {
    /// Tier 1 max simultaneous active watching slots (default: 2, Twitch channel points limit).
    #[serde(alias = "max_concurrent_streams")]
    pub max_active_watching_slots: usize,
    /// Slot assignment strategy: Auto (priorities) vs. Manual (locked Slot 1 / Slot 2).
    #[serde(default)]
    pub slot_selection_mode: SlotSelectionMode,
    /// Manually assigned channel login for Slot 1 (used when `slot_selection_mode == Manual`).
    #[serde(default)]
    pub manual_slot_1: Option<String>,
    /// Manually assigned channel login for Slot 2 (used when `slot_selection_mode == Manual`).
    #[serde(default)]
    pub manual_slot_2: Option<String>,
    /// Tier 2 multiplexed IRC chat presence across ALL live non-paused channels.
    pub irc_chat_presence_enabled: bool,
    pub prioritize_active_drops: bool,
    /// Temporarily lends 1 non-Drops Spade slot for 7 minutes (once per live broadcast)
    /// to newly live eligible channels so their Twitch Watch Streak is preserved (+300 to +450 pts).
    #[serde(default)]
    pub prioritize_watch_streaks: bool,
    /// Prioritize subscribed (Sub) live channels on the 2 active Spade slots
    /// (ordered by sub_tier descending, then manual priority) to maximize pts/h.
    #[serde(default)]
    pub prioritize_subscribed: bool,
    /// Resolution strategy when both Slot 1 and Slot 2 have active Twitch Drops campaigns.
    #[serde(default)]
    pub drops_conflict_policy: DropsConflictPolicy,
    pub auto_claim_bonus_chests: bool,
    pub auto_claim_drops: bool,
    pub auto_join_raids: bool,
    pub auto_claim_moments: bool,
    pub offline_points_refresh_secs: u64,
    pub live_status_fallback_poll_secs: u64,
    /// Optional free `X-API-Key` from `dropsalerts.com` for the public Drops catalog fallback
    /// (lifts the shared 1 req/5 min IP rate limit to 1 req/min per key — helpful on shared VPS IPs).
    #[serde(default)]
    pub drops_catalog_api_key: Option<String>,
}

impl Default for WatchingConfig {
    fn default() -> Self {
        Self {
            max_active_watching_slots: 2,
            slot_selection_mode: SlotSelectionMode::Auto,
            manual_slot_1: None,
            manual_slot_2: None,
            irc_chat_presence_enabled: true,
            prioritize_active_drops: true,
            prioritize_watch_streaks: false,
            prioritize_subscribed: false,
            drops_conflict_policy: DropsConflictPolicy::Ask,
            auto_claim_bonus_chests: true,
            auto_claim_drops: true,
            auto_join_raids: false,
            auto_claim_moments: false,
            offline_points_refresh_secs: 600,
            live_status_fallback_poll_secs: 120,
            drops_catalog_api_key: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct GiveawayConfig {
    pub enabled: bool,
    pub auto_send_global: bool,
    pub windows_notifications: bool,
    pub command_prefix: String,
    /// Level 2: detect isolated plain words without `!` (protected by 5 anti-false-positive safeguards).
    #[serde(alias = "detect_plain_words")]
    pub detect_exact_short_keywords: bool,
    /// Separate safety toggle: never auto-send plain words on main channels unless explicitly enabled.
    pub auto_send_plain_words: bool,
    pub min_unique_users: usize,
    pub window_seconds: u64,
    /// Independent stricter threshold for Level 2 plain words (default: 12 unique users).
    pub plain_min_unique_users: usize,
    /// Independent sliding window for Level 2 plain words (default: 35s).
    pub plain_window_seconds: u64,
    /// Reduced threshold for plain words when a Mod/Streamer/Bot announcement occurred within 3 min
    /// OR when the word matches `priority_keywords` (default: 7 unique users).
    pub mod_boost_min_unique_users: usize,
    pub cooldown_minutes: u64,
    pub jitter_min_ms: u64,
    pub jitter_max_ms: u64,
    pub blacklist: Vec<String>,
    /// Editable EN/FR stopwords ignored by Level 2 plain-word detection.
    pub plain_stopwords: Vec<String>,
    /// Optional whitelist of priority words detected with reduced threshold even without mod cue.
    pub priority_keywords: Vec<String>,
}

impl Default for GiveawayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_send_global: false,
            windows_notifications: true,
            command_prefix: "!".to_string(),
            detect_exact_short_keywords: false,
            auto_send_plain_words: false,
            min_unique_users: 8,
            window_seconds: 45,
            plain_min_unique_users: 12,
            plain_window_seconds: 35,
            mod_boost_min_unique_users: 7,
            cooldown_minutes: 15,
            jitter_min_ms: 2000,
            jitter_max_ms: 7000,
            blacklist: default_giveaway_blacklist(),
            plain_stopwords: default_plain_stopwords(),
            priority_keywords: default_priority_keywords(),
        }
    }
}

pub fn default_plain_stopwords() -> Vec<String> {
    [
        "gg", "bg", "wp", "gl", "hf", "wtf", "lol", "mdr", "ptdr", "lmao", "lmfao", "kekw", "lul",
        "omegalul", "pog", "poggers", "nice", "rip", "ripbozo", "f", "w", "l", "o7", "ez", "oof",
        "bruh", "real", "true", "based", "clap", "hype", "raid", "sub", "oui", "non", "yes", "no",
        "ok", "okay", "hi", "hey", "hello", "yo", "salut", "slt", "coucou", "cc", "bonjour", "bjr",
        "bonsoir", "bsr", "merci", "ty", "thx", "bye", "ciao", "bonne", "nuit", "courage", "force",
        "bravo", "bien", "joué", "cheh", "aie", "mdrr", "mdrrr", "ahah", "haha", "hahaha", "xd",
        "sadge", "monkas", "pepeclap", "catjam",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

pub fn default_priority_keywords() -> Vec<String> {
    [
        "obsidian",
        "obsidienne",
        "sixpack",
        "6pack",
        "voiles",
        "sails",
        "giveaway",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

pub fn default_giveaway_blacklist() -> Vec<String> {
    [
        "!drops",
        "!uptime",
        "!discord",
        "!lurk",
        "!socials",
        "!commands",
        "!watchtime",
        "!points",
        "!rank",
        "!roulette",
        "!gamble",
        "!duel",
        "!sr",
        "!song",
        "!title",
        "!game",
        "!followage",
        "!subcount",
        "!prime",
        "!clip",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchGoalAction {
    NotifyOnly,
    NotifyAndSwitch,
}

impl Default for WatchGoalAction {
    fn default() -> Self {
        Self::NotifyAndSwitch
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatchGoalConfig {
    pub target_minutes: u32,
    #[serde(default)]
    pub action_on_complete: WatchGoalAction,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChannelConfig {
    pub login: String,
    pub channel_id: String,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub priority: usize,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Transparent migration field for legacy 3-state configs (`watch_and_chat`, `chat_only`, `paused`).
    /// Never serialized back out; mapped automatically to `enabled` via `is_enabled()`.
    #[serde(default, rename = "mode", skip_serializing)]
    pub legacy_mode: Option<String>,
    #[serde(default = "default_true")]
    pub giveaway_monitor: bool,
    /// None = inherit global auto_send_global; Some(true/false) = per-channel override
    pub giveaway_auto_send: Option<bool>,
    pub watch_goal: Option<WatchGoalConfig>,
}

impl ChannelConfig {
    /// Effective active status (`true` = active, `false` = paused), transparently migrating
    /// any legacy 3-state `mode` field (`paused` -> `false`, `watch_and_chat`/`chat_only` -> `true`).
    pub fn is_enabled(&self) -> bool {
        match self.legacy_mode.as_deref() {
            Some("paused") => false,
            Some("watch_and_chat") | Some("chat_only") => true,
            _ => self.enabled,
        }
    }

    pub fn normalize_legacy(&mut self) {
        self.enabled = self.is_enabled();
        self.legacy_mode = None;
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RadarConfig {
    /// Independent ON/OFF toggle for the anonymous Giveaways Radar.
    pub enabled: bool,
    /// Global maximum number of simultaneous live channels joined on the anonymous IRC pool (default 150, max 300).
    pub max_online_channels: usize,
    /// Native clickable Windows Toast notifications for Radar detections.
    pub windows_notifications: bool,
    /// Personal channel lists organized by tags (completely separate from main `channels`).
    pub channels: Vec<RadarChannelConfig>,
    /// Monitored Twitch game categories scanned automatically.
    pub categories: Vec<RadarCategoryConfig>,
}

impl Default for RadarConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            max_online_channels: 150,
            windows_notifications: true,
            channels: Vec::new(),
            categories: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadarChannelConfig {
    pub login: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadarCategoryConfig {
    pub id: String,
    pub game_id: Option<String>,
    /// Canonical Twitch category/game name (e.g. "Sea of Thieves").
    pub name: String,
    pub display_name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// ISO language codes (e.g. ["FR", "EN"]); empty = all languages.
    #[serde(default)]
    pub languages: Vec<String>,
    /// Minimum viewer count (default: 5).
    #[serde(default = "default_radar_min_viewers")]
    pub min_viewers: u64,
    /// Maximum viewer count (0 = unlimited).
    #[serde(default)]
    pub max_viewers: u64,
    /// Optional title keyword filters (comma-separated in UI); empty = scan all matching streams.
    #[serde(default)]
    pub title_keywords: Vec<String>,
    /// Per-category live stream limit (default: 50, max: 150).
    #[serde(default = "default_radar_category_limit")]
    pub max_channels: usize,
}

fn default_radar_min_viewers() -> u64 {
    5
}

fn default_radar_category_limit() -> usize {
    50
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookEventType {
    GiveawayDetected,
    GiveawayJoined,
    GiveawayWon,
    DropClaimed,
    BonusChestClaimed,
    WatchStreak,
    RaidJoined,
    MomentClaimed,
    ChannelOnline,
    ChannelOffline,
    ChatMention,
    SystemAlert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebhookSourceFilter {
    All,
    MainChannelsOnly,
    RadarOnly,
}

impl Default for WebhookSourceFilter {
    fn default() -> Self {
        Self::All
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WebhookLanguage {
    /// Default: crisp natural English messages & embeds.
    En,
    /// French messages & embeds.
    Fr,
    /// Follow the TwitchViewer application UI language.
    App,
}

impl Default for WebhookLanguage {
    fn default() -> Self {
        Self::En
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WebhookEmbedFieldTemplate {
    pub name: String,
    pub value: String,
    pub inline: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct WebhookEventTemplate {
    pub content_template: String,
    #[serde(default = "default_true")]
    pub use_embed: bool,
    pub embed_title: String,
    #[serde(default = "default_true")]
    pub embed_url_enabled: bool,
    pub embed_description: String,
    pub embed_color: String,
    pub embed_show_author: bool,
    pub embed_show_thumbnail: bool,
    pub embed_footer: String,
    #[serde(default = "default_true")]
    pub embed_timestamp: bool,
    #[serde(default)]
    pub embed_fields: Vec<WebhookEmbedFieldTemplate>,
}

impl Default for WebhookEventTemplate {
    fn default() -> Self {
        Self {
            content_template: "{mention}".to_string(),
            use_embed: true,
            embed_title: "{channel}".to_string(),
            embed_url_enabled: true,
            embed_description: String::new(),
            embed_color: "#9146FF".to_string(),
            embed_show_author: true,
            embed_show_thumbnail: false,
            embed_footer: "TwitchViewer • {source}".to_string(),
            embed_timestamp: true,
            embed_fields: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookEventRule {
    pub event_type: WebhookEventType,
    #[serde(default)]
    pub mention_target: Option<String>,
    #[serde(default)]
    pub template: Option<WebhookEventTemplate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscordWebhookConfig {
    pub id: String,
    pub name: String,
    pub webhook_url: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub language: WebhookLanguage,
    #[serde(default)]
    pub custom_username: Option<String>,
    #[serde(default)]
    pub events: Vec<WebhookEventRule>,
    #[serde(default)]
    pub source_filter: WebhookSourceFilter,
    #[serde(default)]
    pub tag_filters: Vec<String>,
}
