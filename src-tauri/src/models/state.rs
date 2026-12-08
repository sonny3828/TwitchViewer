use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, mpsc, Mutex, Notify, RwLock};

use super::config::{AppConfig, RadarConfig, CURRENT_SCHEMA_VERSION};
use crate::discord_webhook::DiscordDispatchEvent;
use crate::engine::giveaway::GiveawayConfidence;
use crate::i18n::Lang;
use crate::storage::json_store::JsonStorage;
use crate::storage::secrets::StoredSession;
use crate::twitch::gql::{ActiveDropCampaign, DropProgressItem, TwitchGqlClient};
use crate::twitch::hls::HlsSession;
use crate::twitch::irc::IrcCommand;
use crate::twitch::realtime::RealtimeCommand;
use crate::twitch::spade::SpadeClient;
use crate::updater::{PatchNotesPayload, UpdateInfo};
use crate::web_ui::{CliOptions, WebUiServerHandle};

pub const MAX_LOG_ENTRIES: usize = 500;
pub const MAX_RECENT_GIVEAWAYS: usize = 200;
pub const MAX_RADAR_ALERTS: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StateCache {
    pub schema_version: u32,
    pub channels: HashMap<String, CachedChannelState>,
    pub claimed_drops_history: Vec<ClaimedDropRecord>,
    /// Disk-persisted public Drops catalog fallback so restarts on VPS never hit HTTP 429 immediately.
    #[serde(default)]
    pub cached_public_drops_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub cached_public_drops_campaigns: Vec<ActiveDropCampaign>,
    #[serde(default)]
    pub cached_public_drops_items: Vec<DropProgressItem>,
}

impl Default for StateCache {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            channels: HashMap::new(),
            claimed_drops_history: Vec::new(),
            cached_public_drops_at: None,
            cached_public_drops_campaigns: Vec::new(),
            cached_public_drops_items: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CachedChannelState {
    pub points_balance: Option<u64>,
    pub points_updated_at: Option<DateTime<Utc>>,
    pub watch_goal_accumulated_minutes: u32,
    pub watch_goal_completed: bool,
    pub last_seen_online_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub is_subscribed: bool,
    #[serde(default)]
    pub sub_tier: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimedDropRecord {
    pub drop_id: String,
    pub campaign_name: String,
    pub benefit_name: String,
    pub game_name: String,
    pub claimed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct StatCounters {
    pub points_earned: u64,
    pub minutes_watched: u64,
    pub bonus_chests_claimed: u64,
    pub drops_claimed: u64,
    pub giveaways_detected: u64,
    pub giveaways_participated: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GiveawayRecord {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub channel_login: String,
    pub command: String,
    pub unique_users: usize,
    pub auto_sent: bool,
    pub irc_status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StatsStore {
    pub schema_version: u32,
    pub totals: StatCounters,
    pub daily: HashMap<String, StatCounters>,
    pub recent_giveaways: Vec<GiveawayRecord>,
}

impl Default for StatsStore {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            totals: StatCounters::default(),
            daily: HashMap::new(),
            recent_giveaways: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogCategory {
    Points,
    Drops,
    Giveaways,
    LiveStatus,
    System,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogEntry {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub category: LogCategory,
    pub channel_login: Option<String>,
    pub message: String,
    pub giveaway_command: Option<String>,
    pub giveaway_auto_sent: Option<bool>,
    #[serde(default)]
    pub is_debug: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChannelRuntimeState {
    pub channel_id: String,
    pub login: String,
    pub is_live: bool,
    pub is_watching: bool,
    pub broadcast_id: Option<String>,
    pub game_id: Option<String>,
    pub game_name: Option<String>,
    pub title: Option<String>,
    pub viewer_count: Option<u64>,
    /// Raw Twitch freeform `"Drops"` stream tag (used together with active Drop campaigns).
    #[serde(default)]
    pub has_drops_tag: bool,
    /// True ONLY when this live channel is eligible for a real active Twitch Drop campaign.
    pub has_active_drops: bool,
    #[serde(default)]
    pub active_drop_campaign_id: Option<String>,
    #[serde(default)]
    pub active_drop_campaign_name: Option<String>,
    #[serde(default)]
    pub active_drop_is_account_connected: bool,
    #[serde(default)]
    pub active_drop_requires_account_link: bool,
    #[serde(default)]
    pub active_drop_account_link_url: Option<String>,
    pub points_balance: Option<u64>,
    pub points_session_gain: u64,
    pub points_updated_at: Option<DateTime<Utc>>,
    pub available_claim_id: Option<String>,
    pub session_watched_minutes: u32,
    pub watch_goal_accumulated_minutes: u32,
    pub watch_goal_completed: bool,
    pub irc_joined: bool,
    #[serde(default)]
    pub irc_connecting: bool,
    pub watching_since: Option<i64>,
    pub watching_accumulated_secs: u64,
    pub irc_since: Option<i64>,
    pub irc_accumulated_secs: u64,
    pub watch_streak_loan_active: bool,
    pub watch_streak_watched_minutes: u32,
    pub watch_streak_completed_broadcast_id: Option<String>,
    #[serde(default)]
    pub is_subscribed: bool,
    #[serde(default)]
    pub sub_tier: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthSummary {
    pub authenticated: bool,
    pub login: Option<String>,
    pub user_id: Option<String>,
    pub has_chat_read: bool,
    pub has_chat_edit: bool,
    pub token_expired: bool,
    pub expires_at: Option<DateTime<Utc>>,
}

impl Default for AuthSummary {
    fn default() -> Self {
        Self {
            authenticated: false,
            login: None,
            user_id: None,
            has_chat_read: false,
            has_chat_edit: false,
            token_expired: false,
            expires_at: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct MemoryMetrics {
    pub working_set_mb: f64,
    pub private_bytes_mb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadarAlert {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub channel_login: String,
    pub command: String,
    pub unique_users: usize,
    pub confidence: GiveawayConfidence,
    pub is_plain_word: bool,
    pub source_label: String,
    pub stream_title: Option<String>,
    pub viewer_count: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RadarChannelLiveInfo {
    pub login: String,
    pub display_name: String,
    pub is_live: bool,
    pub title: Option<String>,
    pub game_name: Option<String>,
    pub viewer_count: Option<u64>,
    pub language: Option<String>,
    pub joined_irc: bool,
    pub source_labels: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RadarCategoryRuntime {
    pub category_id: String,
    pub matched_live_count: usize,
    pub joined_live_count: usize,
    pub last_scanned_at: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RadarSummary {
    pub enabled: bool,
    pub active_sockets: usize,
    pub listening_count: usize,
    pub alerts_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadarSnapshot {
    pub config: RadarConfig,
    pub active_sockets: usize,
    pub listening_count: usize,
    pub live_channels: HashMap<String, RadarChannelLiveInfo>,
    pub category_runtime: HashMap<String, RadarCategoryRuntime>,
    pub alerts: Vec<RadarAlert>,
    pub last_list_scan_at: Option<DateTime<Utc>>,
    pub last_category_scan_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct WebUiEvent {
    pub event: String,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DropsAutoFarmState {
    pub campaign_id: Option<String>,
    pub campaign_name: Option<String>,
    pub game_name: Option<String>,
    pub channel_id: Option<String>,
    pub channel_login: Option<String>,
    pub channel_display_name: Option<String>,
    /// True when the channel is not part of the user's saved channels list and will be cleaned up
    /// automatically when Auto-Farm stops or completes.
    pub is_temporary_channel: bool,
    /// True when Auto-Farm is active for a campaign but no eligible live channel is currently online.
    pub waiting_for_live: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSnapshot {
    pub config: AppConfig,
    pub resolved_language: Lang,
    pub paused: bool,
    pub auth: AuthSummary,
    pub hermes_connected: bool,
    pub irc_connected: bool,
    /// Single source of truth from Rust scheduler: exact `channel_login` in Slot 1.
    pub slot_1: Option<String>,
    /// Single source of truth from Rust scheduler: exact `channel_login` in Slot 2.
    pub slot_2: Option<String>,
    /// True when BOTH Slot 1 and Slot 2 have active Drops campaigns and user selection is required.
    pub drops_conflict: bool,
    /// Exact lowercase `channel_login` currently receiving foreground Drops focus (`hidden: false`).
    pub selected_drops_channel: Option<String>,
    /// Active campaign Auto-Farm state (with automatic live channel rotation).
    pub drops_auto_farm: DropsAutoFarmState,
    pub channels_runtime: HashMap<String, ChannelRuntimeState>,
    pub drops: Vec<DropProgressItem>,
    pub active_campaigns: Vec<ActiveDropCampaign>,
    pub claimed_drops_history: Vec<ClaimedDropRecord>,
    pub stats: StatsStore,
    pub logs: Vec<LogEntry>,
    pub memory: MemoryMetrics,
    pub webview_reopen_count: u64,
    pub radar_summary: RadarSummary,
    /// Host operating system reported by the Rust backend (`"windows"`, `"linux"`, `"macos"`).
    pub platform: String,
    /// True when running in `--headless` CLI/server mode without a desktop GUI.
    pub is_headless: bool,
}

pub struct AppState {
    pub storage: Arc<JsonStorage>,
    pub http: Client,
    pub gql: TwitchGqlClient,
    pub spade: SpadeClient,
    pub config: RwLock<AppConfig>,
    pub cache: RwLock<StateCache>,
    pub stats: RwLock<StatsStore>,
    pub session: RwLock<Option<StoredSession>>,
    pub auth: RwLock<AuthSummary>,
    pub slot_1: RwLock<Option<String>>,
    pub slot_2: RwLock<Option<String>>,
    pub drops_conflict: RwLock<bool>,
    pub selected_drops_channel: RwLock<Option<String>>,
    /// Active campaign Auto-Farm state (`auto_farm_campaign_id` + temporary live channel rotation).
    pub auto_farm: RwLock<DropsAutoFarmState>,
    /// Cached `DropCampaignDetails` fetched for all active Twitch campaigns (10-minute TTL).
    pub cached_campaign_details: RwLock<(Option<Instant>, Vec<ActiveDropCampaign>, Vec<DropProgressItem>)>,
    /// Cached public Drops catalog fallback (`https://twitch-drops-api.sunkwi.com/v2/drops`,
    /// 6–10 min TTL to stay well under the free 5-min rate limit, also persisted in `state_cache.json`).
    pub cached_public_catalog: RwLock<(Option<Instant>, Vec<ActiveDropCampaign>, Vec<DropProgressItem>)>,
    /// Strict backoff deadline after a `429 Too Many Requests` or error from the public Drops catalog.
    pub public_catalog_backoff_until: RwLock<Option<Instant>>,
    /// Prevents concurrent Auto-Farm channel rotation lookups from racing each other.
    pub auto_farm_rotate_guard: Mutex<()>,
    pub warned_unlinked_campaigns: RwLock<HashSet<String>>,
    pub warned_no_drops_channels: RwLock<HashSet<String>>,
    /// Tracks whether an empty `ViewerDropsDashboard` diagnostic has already been emitted this session.
    pub warned_empty_dashboard: AtomicBool,
    /// Tracks last Drops sync diagnostic signature so Logs stay clean (only logged on change or forced refresh).
    pub last_drops_sync_diag: RwLock<Option<String>>,
    /// Tracks last `DropCurrentSessionContext` diagnostic per channel so we log changes cleanly without spam.
    pub last_drops_session_diag: RwLock<HashMap<String, String>>,
    pub spade_confirmed_broadcasts: RwLock<HashSet<String>>,
    /// Tracks `channel_id::broadcast_id` keys whose `PlaybackAccessToken_Template` session has been initialized.
    pub playback_initialized_broadcasts: RwLock<HashSet<String>>,
    /// Per-channel timestamp of the last accepted `minute-watched` beacon to enforce a strict >= 59s cadence.
    pub spade_last_sent_at: RwLock<HashMap<String, Instant>>,
    /// Tracks the last channel and time a Spade beacon was sent globally to stagger Slot 1 & Slot 2 by 15s.
    pub spade_last_global_sent: RwLock<Option<(String, Instant)>>,
    /// Active lightweight Usher HLS sessions (`channel_id -> HlsSession`) for watching slots.
    pub hls_sessions: RwLock<HashMap<String, HlsSession>>,
    /// Tracks whether Hermes has connected at least once (to distinguish connect vs. reconnect logs).
    pub hermes_ever_connected: AtomicBool,
    /// Tracks whether the first IRC keepalive PONG has been logged for the current connection.
    pub irc_keepalive_logged: AtomicBool,
    /// Tracks channels whose official Twitch `chatters` presence was already confirmed in Logs.
    pub irc_chatters_verified_channels: RwLock<HashSet<String>>,
    pub channels_runtime: RwLock<HashMap<String, ChannelRuntimeState>>,
    pub drops: RwLock<Vec<DropProgressItem>>,
    pub active_campaigns: RwLock<Vec<ActiveDropCampaign>>,
    pub logs: RwLock<VecDeque<LogEntry>>,
    /// 30-second deduplication cache for identical `LogCategory::Error` messages.
    pub recent_error_logs: RwLock<HashMap<String, Instant>>,
    /// Single-flight + cooldown guard preventing burst `ViewerDropsDashboard` / `Inventory` calls.
    pub drops_refresh_guard: Mutex<Option<Instant>>,
    pub joined_raid_ids: RwLock<VecDeque<String>>,
    pub radar_alerts: RwLock<VecDeque<RadarAlert>>,
    pub radar_live_channels: RwLock<HashMap<String, RadarChannelLiveInfo>>,
    pub radar_category_runtime: RwLock<HashMap<String, RadarCategoryRuntime>>,
    pub radar_active_sockets: AtomicUsize,
    pub radar_last_list_scan_at: RwLock<Option<DateTime<Utc>>>,
    pub radar_last_category_scan_at: RwLock<Option<DateTime<Utc>>>,
    pub radar_notify: Arc<Notify>,
    pub updater_info: RwLock<Option<UpdateInfo>>,
    pub updater_last_checked_at: RwLock<Option<DateTime<Utc>>>,
    pub update_in_progress: AtomicBool,
    pub pending_whats_new: RwLock<Option<PatchNotesPayload>>,
    pub paused: AtomicBool,
    pub is_quitting: AtomicBool,
    pub debug_mode: AtomicBool,
    pub resolved_lang: AtomicU8,
    pub hermes_connected: AtomicBool,
    pub irc_connected: AtomicBool,
    pub webview_reopen_count: AtomicU64,
    pub hermes_cmd_tx: RwLock<Option<mpsc::Sender<RealtimeCommand>>>,
    pub irc_cmd_tx: RwLock<Option<mpsc::Sender<IrcCommand>>>,
    pub discord_tx: RwLock<Option<mpsc::Sender<DiscordDispatchEvent>>>,
    pub cli_options: CliOptions,
    pub web_ui_server: RwLock<Option<WebUiServerHandle>>,
    pub web_events_tx: broadcast::Sender<WebUiEvent>,
    pub engine_notify: Arc<Notify>,
}

impl AppState {
    pub fn new(
        storage: JsonStorage,
        http: Client,
        config: AppConfig,
        cache: StateCache,
        stats: StatsStore,
    ) -> Self {
        let mut channels_runtime = HashMap::with_capacity(config.channels.len());
        for ch in &config.channels {
            let cached = cache.channels.get(&ch.channel_id);
            channels_runtime.insert(
                ch.channel_id.clone(),
                ChannelRuntimeState {
                    channel_id: ch.channel_id.clone(),
                    login: ch.login.clone(),
                    points_balance: cached.and_then(|c| c.points_balance),
                    points_updated_at: cached.and_then(|c| c.points_updated_at),
                    watch_goal_accumulated_minutes: cached
                        .map(|c| c.watch_goal_accumulated_minutes)
                        .unwrap_or(0),
                    watch_goal_completed: cached.map(|c| c.watch_goal_completed).unwrap_or(false),
                    is_subscribed: cached.map(|c| c.is_subscribed).unwrap_or(false),
                    sub_tier: cached.and_then(|c| c.sub_tier),
                    ..Default::default()
                },
            );
        }

        let resolved_lang = Lang::resolve(config.system.language);
        let initial_debug_mode = config.system.debug_mode;
        let spade = SpadeClient::new(http.clone());
        let gql = TwitchGqlClient::new(
            http.clone(),
            spade.device_id().to_string(),
            spade.client_session_id().to_string(),
        );

        // Hydrate in-memory public Drops catalog cache from disk if saved recently (< 12h),
        // preventing unnecessary HTTP 429 bursts right after restarts or in-app self-updates.
        let hydrated_public_catalog = if !cache.cached_public_drops_campaigns.is_empty() {
            let age_secs = cache
                .cached_public_drops_at
                .map(|ts| (Utc::now() - ts).num_seconds().max(0) as u64)
                .unwrap_or(u64::MAX);
            if age_secs < 12 * 3600 {
                let approx_instant = Instant::now()
                    .checked_sub(Duration::from_secs(age_secs))
                    .unwrap_or_else(Instant::now);
                (
                    Some(approx_instant),
                    cache.cached_public_drops_campaigns.clone(),
                    cache.cached_public_drops_items.clone(),
                )
            } else {
                (None, Vec::new(), Vec::new())
            }
        } else {
            (None, Vec::new(), Vec::new())
        };

        let (web_events_tx, _) = broadcast::channel(256);

        Self {
            storage: Arc::new(storage),
            http,
            gql,
            spade,
            config: RwLock::new(config),
            cache: RwLock::new(cache),
            stats: RwLock::new(stats),
            session: RwLock::new(None),
            auth: RwLock::new(AuthSummary::default()),
            slot_1: RwLock::new(None),
            slot_2: RwLock::new(None),
            drops_conflict: RwLock::new(false),
            selected_drops_channel: RwLock::new(None),
            auto_farm: RwLock::new(DropsAutoFarmState::default()),
            cached_campaign_details: RwLock::new((None, Vec::new(), Vec::new())),
            cached_public_catalog: RwLock::new(hydrated_public_catalog),
            public_catalog_backoff_until: RwLock::new(None),
            auto_farm_rotate_guard: Mutex::new(()),
            warned_unlinked_campaigns: RwLock::new(HashSet::new()),
            warned_no_drops_channels: RwLock::new(HashSet::new()),
            warned_empty_dashboard: AtomicBool::new(false),
            last_drops_sync_diag: RwLock::new(None),
            last_drops_session_diag: RwLock::new(HashMap::new()),
            spade_confirmed_broadcasts: RwLock::new(HashSet::new()),
            playback_initialized_broadcasts: RwLock::new(HashSet::new()),
            spade_last_sent_at: RwLock::new(HashMap::new()),
            spade_last_global_sent: RwLock::new(None),
            hls_sessions: RwLock::new(HashMap::new()),
            hermes_ever_connected: AtomicBool::new(false),
            irc_keepalive_logged: AtomicBool::new(false),
            irc_chatters_verified_channels: RwLock::new(HashSet::new()),
            channels_runtime: RwLock::new(channels_runtime),
            drops: RwLock::new(Vec::new()),
            active_campaigns: RwLock::new(Vec::new()),
            logs: RwLock::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)),
            recent_error_logs: RwLock::new(HashMap::new()),
            drops_refresh_guard: Mutex::new(None),
            joined_raid_ids: RwLock::new(VecDeque::with_capacity(64)),
            radar_alerts: RwLock::new(VecDeque::with_capacity(MAX_RADAR_ALERTS)),
            radar_live_channels: RwLock::new(HashMap::new()),
            radar_category_runtime: RwLock::new(HashMap::new()),
            radar_active_sockets: AtomicUsize::new(0),
            radar_last_list_scan_at: RwLock::new(None),
            radar_last_category_scan_at: RwLock::new(None),
            radar_notify: Arc::new(Notify::new()),
            updater_info: RwLock::new(None),
            updater_last_checked_at: RwLock::new(None),
            update_in_progress: AtomicBool::new(false),
            pending_whats_new: RwLock::new(None),
            paused: AtomicBool::new(false),
            is_quitting: AtomicBool::new(false),
            debug_mode: AtomicBool::new(initial_debug_mode),
            resolved_lang: AtomicU8::new(resolved_lang.as_u8()),
            hermes_connected: AtomicBool::new(false),
            irc_connected: AtomicBool::new(false),
            webview_reopen_count: AtomicU64::new(0),
            hermes_cmd_tx: RwLock::new(None),
            irc_cmd_tx: RwLock::new(None),
            discord_tx: RwLock::new(None),
            cli_options: CliOptions::default(),
            web_ui_server: RwLock::new(None),
            web_events_tx,
            engine_notify: Arc::new(Notify::new()),
        }
    }

    pub fn with_cli_options(mut self, cli_options: CliOptions) -> Self {
        self.cli_options = cli_options;
        self
    }

    /// Broadcasts a real-time event to any connected `--web-ui` SSE clients.
    /// Zero allocation/serialization cost when no web browser is connected.
    pub fn broadcast_web_event<S: Serialize>(&self, event: &str, payload: &S) {
        if self.web_events_tx.receiver_count() == 0 {
            return;
        }
        if let Ok(val) = serde_json::to_value(payload) {
            let _ = self.web_events_tx.send(WebUiEvent {
                event: event.to_string(),
                payload: val,
            });
        }
    }

    pub fn lang(&self) -> Lang {
        Lang::from_u8(self.resolved_lang.load(Ordering::Relaxed))
    }

    pub fn set_resolved_lang(&self, lang: Lang) {
        self.resolved_lang.store(lang.as_u8(), Ordering::Relaxed);
    }

    pub fn is_debug_mode(&self) -> bool {
        self.debug_mode.load(Ordering::Relaxed)
    }

    pub fn set_debug_mode(&self, enabled: bool) {
        self.debug_mode.store(enabled, Ordering::Relaxed);
    }

    /// Pushes a log entry into the in-memory ring buffer.
    /// Drops `is_debug` entries immediately when Debug Mode is disabled.
    /// Deduplicates strictly identical `LogCategory::Error` messages for 30 seconds so the
    /// Logs tab is never flooded by repeated transient errors. Returns `true` if pushed.
    pub async fn push_log(&self, entry: LogEntry) -> bool {
        if entry.is_debug && !self.is_debug_mode() {
            return false;
        }
        if entry.category == LogCategory::Error {
            let mut recent = self.recent_error_logs.write().await;
            let now = Instant::now();
            if let Some(prev) = recent.get(&entry.message) {
                if now.duration_since(*prev) < Duration::from_secs(30) {
                    return false;
                }
            }
            if recent.len() > 128 {
                recent.retain(|_, ts| now.duration_since(*ts) < Duration::from_secs(60));
            }
            recent.insert(entry.message.clone(), now);
        }
        let mut logs = self.logs.write().await;
        if logs.len() >= MAX_LOG_ENTRIES {
            logs.pop_front();
        }
        logs.push_back(entry);
        true
    }

    pub async fn push_radar_alert(&self, alert: RadarAlert) {
        let mut alerts = self.radar_alerts.write().await;
        if alerts.len() >= MAX_RADAR_ALERTS {
            alerts.pop_back();
        }
        alerts.push_front(alert);
    }

    pub async fn radar_summary(&self) -> RadarSummary {
        let enabled = self.config.read().await.radar.enabled;
        let active_sockets = self.radar_active_sockets.load(Ordering::Relaxed);
        let listening_count = self
            .radar_live_channels
            .read()
            .await
            .values()
            .filter(|c| c.joined_irc)
            .count();
        let alerts_count = self.radar_alerts.read().await.len();
        RadarSummary {
            enabled,
            active_sockets,
            listening_count,
            alerts_count,
        }
    }

    pub async fn watching_count(&self) -> usize {
        self.channels_runtime
            .read()
            .await
            .values()
            .filter(|c| c.is_watching)
            .count()
    }

    pub async fn irc_joined_count(&self) -> usize {
        self.channels_runtime
            .read()
            .await
            .values()
            .filter(|c| c.irc_joined)
            .count()
    }

    pub async fn broadcast_session_to_sockets(&self, session: Option<StoredSession>) {
        if let Some(tx) = self.hermes_cmd_tx.read().await.clone() {
            let _ = tx.send(RealtimeCommand::UpdateSession(session.clone())).await;
        }
        if let Some(tx) = self.irc_cmd_tx.read().await.clone() {
            let _ = tx.send(IrcCommand::UpdateSession(session)).await;
        }
        self.engine_notify.notify_one();
    }

    /// Non-blocking fire-and-forget dispatch to the background Discord Webhooks worker.
    pub fn dispatch_discord(&self, event: DiscordDispatchEvent) {
        if let Ok(guard) = self.discord_tx.try_read() {
            if let Some(ref tx) = *guard {
                let _ = tx.try_send(event);
            }
        }
    }

    pub async fn record_stat<F>(&self, mut updater: F)
    where
        F: FnMut(&mut StatCounters),
    {
        let today = Utc::now().format("%Y-%m-%d").to_string();
        let mut stats = self.stats.write().await;
        updater(&mut stats.totals);
        let day_entry = stats.daily.entry(today).or_default();
        updater(day_entry);
        let _ = self.storage.save_stats(&stats);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::config::SystemConfig;

    #[test]
    fn system_config_debug_mode_defaults_false_and_deserializes_legacy_json() {
        assert!(!SystemConfig::default().debug_mode);

        let legacy_json = r#"{"autostart":true,"close_to_tray":true}"#;
        let parsed: SystemConfig = serde_json::from_str(legacy_json).expect("legacy json");
        assert!(parsed.autostart);
        assert!(!parsed.debug_mode);
    }

    #[tokio::test]
    async fn push_log_filters_debug_entries_dynamically_at_runtime() {
        let tmp = std::env::temp_dir().join(format!(
            "twitchviewer_debug_test_{}",
            uuid::Uuid::new_v4()
        ));
        let storage = JsonStorage::new(tmp.clone()).expect("temp storage");
        let state = AppState::new(
            storage,
            Client::new(),
            AppConfig::default(),
            StateCache::default(),
            StatsStore::default(),
        );
        assert!(!state.is_debug_mode());

        let debug_entry = LogEntry {
            id: "dbg-1".to_string(),
            timestamp: Utc::now(),
            category: LogCategory::Drops,
            channel_login: Some("channel".to_string()),
            message: "[Spade Debug] payload".to_string(),
            giveaway_command: None,
            giveaway_auto_sent: None,
            is_debug: true,
        };
        let normal_entry = LogEntry {
            id: "usr-1".to_string(),
            timestamp: Utc::now(),
            category: LogCategory::Points,
            channel_login: Some("channel".to_string()),
            message: "+50 pts".to_string(),
            giveaway_command: None,
            giveaway_auto_sent: None,
            is_debug: false,
        };

        assert!(!state.push_log(debug_entry.clone()).await);
        assert!(state.push_log(normal_entry).await);
        assert_eq!(state.logs.read().await.len(), 1);

        // Hot-toggle Debug Mode ON without restarting
        state.set_debug_mode(true);
        assert!(state.push_log(debug_entry).await);
        assert_eq!(state.logs.read().await.len(), 2);
        assert!(state.logs.read().await.back().unwrap().is_debug);

        let _ = std::fs::remove_dir_all(tmp);
    }
}
