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
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            system: SystemConfig::default(),
            watching: WatchingConfig::default(),
            giveaways: GiveawayConfig::default(),
            channels: Vec::new(),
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
}

impl Default for SystemConfig {
    fn default() -> Self {
        Self {
            autostart: false,
            start_minimized_to_tray: false,
            close_to_tray: true,
            language: LanguageSetting::Auto,
        }
    }
}

/// 2-tier multi-channel architecture:
/// - Tier 1 (Active Watching / Spade `minute-watched`): capped at 2 concurrent streams by default
///   (Twitch channel points limit; 1 active Drops campaign slot prioritized at a time).
/// - Tier 2 (IRC Chat Presence / multiplexed `JOIN`): joins ALL enabled live channels with no 2-slot cap
///   to accumulate third-party bot watchtime (StreamElements, Wizebot, Streamlabs...) and monitor giveaways.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchingConfig {
    /// Tier 1 max simultaneous active watching slots (default: 2, Twitch channel points limit).
    #[serde(alias = "max_concurrent_streams")]
    pub max_active_watching_slots: usize,
    /// Tier 2 multiplexed IRC chat presence across ALL enabled live channels.
    pub irc_chat_presence_enabled: bool,
    pub prioritize_active_drops: bool,
    /// Temporarily lends 1 non-Drops Spade slot for 7 minutes (once per live broadcast)
    /// to newly live enabled channels so their Twitch Watch Streak is preserved (+300 to +450 pts).
    #[serde(default = "default_true")]
    pub prioritize_watch_streaks: bool,
    pub auto_claim_bonus_chests: bool,
    pub auto_claim_drops: bool,
    pub auto_join_raids: bool,
    pub auto_claim_moments: bool,
    pub offline_points_refresh_secs: u64,
    pub live_status_fallback_poll_secs: u64,
}

impl Default for WatchingConfig {
    fn default() -> Self {
        Self {
            max_active_watching_slots: 2,
            irc_chat_presence_enabled: true,
            prioritize_active_drops: true,
            prioritize_watch_streaks: true,
            auto_claim_bonus_chests: true,
            auto_claim_drops: true,
            auto_join_raids: false,
            auto_claim_moments: false,
            offline_points_refresh_secs: 600,
            live_status_fallback_poll_secs: 120,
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
    pub detect_exact_short_keywords: bool,
    pub min_unique_users: usize,
    pub window_seconds: u64,
    pub cooldown_minutes: u64,
    pub jitter_min_ms: u64,
    pub jitter_max_ms: u64,
    pub blacklist: Vec<String>,
}

impl Default for GiveawayConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_send_global: false,
            windows_notifications: true,
            command_prefix: "!".to_string(),
            detect_exact_short_keywords: false,
            min_unique_users: 8,
            window_seconds: 45,
            cooldown_minutes: 15,
            jitter_min_ms: 2000,
            jitter_max_ms: 7000,
            blacklist: default_giveaway_blacklist(),
        }
    }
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
    #[serde(default = "default_true")]
    pub giveaway_monitor: bool,
    /// None = inherit global auto_send_global; Some(true/false) = per-channel override
    pub giveaway_auto_send: Option<bool>,
    pub watch_goal: Option<WatchGoalConfig>,
}

fn default_true() -> bool {
    true
}
