export type LanguageSetting = "auto" | "en" | "fr";
export type ResolvedLanguage = "en" | "fr";
export type WatchGoalAction = "notify_only" | "notify_and_switch";
export type SlotSelectionMode = "auto" | "manual";
export type DropsConflictPolicy = "ask" | "auto_slot_1";
export type LogCategory =
  | "points"
  | "drops"
  | "giveaways"
  | "live_status"
  | "system"
  | "error";

export interface SystemConfig {
  autostart: boolean;
  start_minimized_to_tray: boolean;
  close_to_tray: boolean;
  language: LanguageSetting;
  last_seen_version: string | null;
  debug_mode: boolean;
}

export type InstallMode = "installed" | "portable";

export interface UpdateInfo {
  current_version: string;
  latest_version: string;
  tag_name: string;
  versions_behind: number;
  mandatory: boolean;
  install_mode: InstallMode;
  asset_name: string;
  asset_download_url: string;
  asset_size: number;
  sha256sums_url: string | null;
  release_url: string;
  published_at: string | null;
  raw_body: string;
  notes_en: string;
  notes_fr: string;
}

export interface PatchNotesPayload {
  version: string;
  notes_en: string;
  notes_fr: string;
  release_url: string;
}

export interface UpdaterStatusSnapshot {
  current_version: string;
  install_mode: InstallMode;
  update_info: UpdateInfo | null;
  update_in_progress: boolean;
  pending_whats_new: PatchNotesPayload | null;
  last_checked_at: string | null;
}

export interface UpdateProgressPayload {
  stage: "downloading" | "verifying" | "installing" | "error";
  percent: number;
  downloaded_bytes: number;
  total_bytes: number;
  error: string | null;
}

export interface WatchingConfig {
  max_active_watching_slots: number;
  slot_selection_mode: SlotSelectionMode;
  manual_slot_1: string | null;
  manual_slot_2: string | null;
  irc_chat_presence_enabled: boolean;
  prioritize_active_drops: boolean;
  prioritize_watch_streaks: boolean;
  prioritize_subscribed: boolean;
  drops_conflict_policy: DropsConflictPolicy;
  auto_claim_bonus_chests: boolean;
  auto_claim_drops: boolean;
  auto_join_raids: boolean;
  auto_claim_moments: boolean;
  offline_points_refresh_secs: number;
  live_status_fallback_poll_secs: number;
  drops_catalog_api_key?: string | null;
}

export type GiveawayConfidence =
  | "command"
  | "mod_boost"
  | "priority_keyword"
  | "plain_word";

export interface GiveawayConfig {
  enabled: boolean;
  auto_send_global: boolean;
  windows_notifications: boolean;
  command_prefix: string;
  detect_exact_short_keywords: boolean;
  auto_send_plain_words: boolean;
  min_unique_users: number;
  window_seconds: number;
  plain_min_unique_users: number;
  plain_window_seconds: number;
  mod_boost_min_unique_users: number;
  cooldown_minutes: number;
  jitter_min_ms: number;
  jitter_max_ms: number;
  blacklist: string[];
  plain_stopwords: string[];
  priority_keywords: string[];
}

export interface RadarChannelConfig {
  login: string;
  tags: string[];
  enabled: boolean;
}

export interface RadarCategoryConfig {
  id: string;
  game_id: string | null;
  name: string;
  display_name: string;
  enabled: boolean;
  languages: string[];
  min_viewers: number;
  max_viewers: number;
  title_keywords: string[];
  max_channels: number;
}

export interface RadarConfig {
  enabled: boolean;
  max_online_channels: number;
  windows_notifications: boolean;
  channels: RadarChannelConfig[];
  categories: RadarCategoryConfig[];
}

export interface RadarAlert {
  id: string;
  timestamp: string;
  channel_login: string;
  command: string;
  unique_users: number;
  confidence: GiveawayConfidence;
  is_plain_word: boolean;
  source_label: string;
  stream_title: string | null;
  viewer_count: number | null;
}

export interface RadarChannelLiveInfo {
  login: string;
  display_name: string;
  is_live: boolean;
  title: string | null;
  game_name: string | null;
  viewer_count: number | null;
  language: string | null;
  joined_irc: boolean;
  source_labels: string[];
}

export interface RadarCategoryRuntime {
  category_id: string;
  matched_live_count: number;
  joined_live_count: number;
  last_scanned_at: string | null;
  last_error: string | null;
}

export interface RadarSummary {
  enabled: boolean;
  active_sockets: number;
  listening_count: number;
  alerts_count: number;
}

export interface RadarSnapshot {
  config: RadarConfig;
  active_sockets: number;
  listening_count: number;
  live_channels: Record<string, RadarChannelLiveInfo>;
  category_runtime: Record<string, RadarCategoryRuntime>;
  alerts: RadarAlert[];
  last_list_scan_at: string | null;
  last_category_scan_at: string | null;
}

export interface RadarImportResult {
  added: number;
  tagged: number;
  skipped: number;
  total_channels: number;
}

export interface ReadTextFileResult {
  content: string;
  suggested_tag: string;
}

export interface TwitchCategorySuggestion {
  id: string;
  name: string;
  display_name: string;
  slug: string | null;
}

export interface WatchGoalConfig {
  target_minutes: number;
  action_on_complete: WatchGoalAction;
}

export interface ChannelConfig {
  login: string;
  channel_id: string;
  display_name: string;
  avatar_url: string | null;
  priority: number;
  enabled: boolean;
  giveaway_monitor: boolean;
  giveaway_auto_send: boolean | null;
  watch_goal: WatchGoalConfig | null;
}

export type WebhookEventType =
  | "giveaway_detected"
  | "giveaway_joined"
  | "giveaway_won"
  | "drop_claimed"
  | "bonus_chest_claimed"
  | "watch_streak"
  | "raid_joined"
  | "moment_claimed"
  | "channel_online"
  | "channel_offline"
  | "chat_mention"
  | "system_alert";

export type WebhookSourceFilter =
  | "all"
  | "main_channels_only"
  | "radar_only";

export type WebhookLanguage = "en" | "fr" | "app";

export interface WebhookEmbedFieldTemplate {
  name: string;
  value: string;
  inline: boolean;
}

export interface WebhookEventTemplate {
  content_template: string;
  use_embed: boolean;
  embed_title: string;
  embed_url_enabled: boolean;
  embed_description: string;
  embed_color: string;
  embed_show_author: boolean;
  embed_show_thumbnail: boolean;
  embed_footer: string;
  embed_timestamp: boolean;
  embed_fields: WebhookEmbedFieldTemplate[];
}

export interface WebhookEventRule {
  event_type: WebhookEventType;
  mention_target: string | null;
  template: WebhookEventTemplate | null;
}

export interface DiscordWebhookConfig {
  id: string;
  name: string;
  webhook_url: string;
  enabled: boolean;
  language: WebhookLanguage;
  custom_username: string | null;
  events: WebhookEventRule[];
  source_filter: WebhookSourceFilter;
  tag_filters: string[];
}

export interface DiscordTestResult {
  status_code: number;
  message: string;
}

export interface ExternalNotificationsConfig {
  ntfy_enabled: boolean;
  ntfy_server_url: string;
  ntfy_topic: string;
  ntfy_token: string | null;
  notify_giveaway_detected: boolean;
  notify_giveaway_joined: boolean;
  notify_giveaway_won: boolean;
  notify_drop_claimed: boolean;
}

export interface WebUiConfig {
  web_ui_enabled: boolean;
  web_ui_port: number;
  web_ui_bind: string;
  web_ui_password: string;
}

export interface AppConfig {
  schema_version: number;
  system: SystemConfig;
  watching: WatchingConfig;
  giveaways: GiveawayConfig;
  channels: ChannelConfig[];
  radar: RadarConfig;
  discord_webhooks: DiscordWebhookConfig[];
  external_notifications: ExternalNotificationsConfig;
  web_ui: WebUiConfig;
}

export interface AuthSummary {
  authenticated: boolean;
  login: string | null;
  user_id: string | null;
  has_chat_read: boolean;
  has_chat_edit: boolean;
  token_expired: boolean;
  expires_at: string | null;
}

export interface DeviceCodeStart {
  device_code: string;
  user_code: string;
  verification_uri: string;
  expires_in: number;
  interval: number;
  client_id: string;
}

export type DevicePollResult =
  | { status: "pending" }
  | { status: "slow_down" }
  | { status: "expired" }
  | { status: "denied" }
  | { status: "authorized"; summary: AuthSummary };

export interface ChannelRuntimeState {
  channel_id: string;
  login: string;
  is_live: boolean;
  is_watching: boolean;
  broadcast_id: string | null;
  game_id: string | null;
  game_name: string | null;
  title: string | null;
  viewer_count: number | null;
  has_drops_tag: boolean;
  has_active_drops: boolean;
  active_drop_campaign_id: string | null;
  active_drop_campaign_name: string | null;
  active_drop_is_account_connected: boolean;
  active_drop_requires_account_link: boolean;
  active_drop_account_link_url: string | null;
  points_balance: number | null;
  points_session_gain: number;
  points_updated_at: string | null;
  available_claim_id: string | null;
  session_watched_minutes: number;
  watch_goal_accumulated_minutes: number;
  watch_goal_completed: boolean;
  irc_joined: boolean;
  irc_connecting: boolean;
  watching_since: number | null;
  watching_accumulated_secs: number;
  irc_since: number | null;
  irc_accumulated_secs: number;
  watch_streak_loan_active: boolean;
  watch_streak_watched_minutes: number;
  watch_streak_completed_broadcast_id: string | null;
  is_subscribed: boolean;
  sub_tier: number | null;
}

export type DropCampaignType = "watch" | "sub_gift" | "other";

export interface DropProgressItem {
  drop_id: string;
  drop_instance_id: string | null;
  benefit_ids?: string[];
  campaign_id: string;
  campaign_name: string;
  game_id: string | null;
  game_name: string | null;
  benefit_name: string;
  image_url: string | null;
  campaign_image_url?: string | null;
  campaign_description?: string | null;
  account_link_url: string | null;
  details_url?: string | null;
  current_minutes: number;
  required_minutes: number;
  required_subs?: number | null;
  campaign_type?: DropCampaignType;
  is_farmable?: boolean;
  is_claimed: boolean;
  start_at: string | null;
  end_at: string | null;
  allowed_channel_ids: string[];
  allowed_channel_logins?: string[];
  allow_is_enabled: boolean;
  is_account_connected: boolean;
  requires_account_link: boolean;
}

export interface ActiveDropCampaign {
  id: string;
  name: string;
  description?: string | null;
  game_id: string | null;
  game_name: string | null;
  image_url: string | null;
  account_link_url: string | null;
  details_url?: string | null;
  campaign_type?: DropCampaignType;
  is_farmable?: boolean;
  is_completed?: boolean;
  required_subs?: number | null;
  start_at: string | null;
  end_at: string | null;
  allowed_channel_ids: string[];
  allowed_channel_logins?: string[];
  allow_is_enabled: boolean;
  is_account_connected: boolean;
  requires_account_link: boolean;
}

export interface ClaimedDropRecord {
  drop_id: string;
  campaign_name: string;
  benefit_name: string;
  game_name: string;
  claimed_at: string;
}

export interface StatCounters {
  points_earned: number;
  minutes_watched: number;
  bonus_chests_claimed: number;
  drops_claimed: number;
  giveaways_detected: number;
  giveaways_participated: number;
}

export interface GiveawayRecord {
  id: string;
  timestamp: string;
  channel_login: string;
  command: string;
  unique_users: number;
  auto_sent: boolean;
  irc_status: string;
}

export interface StatsStore {
  schema_version: number;
  totals: StatCounters;
  daily: Record<string, StatCounters>;
  recent_giveaways: GiveawayRecord[];
}

export interface LogEntry {
  id: string;
  timestamp: string;
  category: LogCategory;
  channel_login: string | null;
  message: string;
  giveaway_command: string | null;
  giveaway_auto_sent: boolean | null;
  is_debug?: boolean;
}

export interface MemoryMetrics {
  working_set_mb: number;
  private_bytes_mb: number;
}

export interface DropsAutoFarmState {
  campaign_id: string | null;
  campaign_name: string | null;
  game_name: string | null;
  channel_id: string | null;
  channel_login: string | null;
  channel_display_name: string | null;
  is_temporary_channel: boolean;
  waiting_for_live: boolean;
}

export interface AppSnapshot {
  config: AppConfig;
  resolved_language: ResolvedLanguage;
  paused: boolean;
  auth: AuthSummary;
  hermes_connected: boolean;
  irc_connected: boolean;
  slot_1: string | null;
  slot_2: string | null;
  drops_conflict: boolean;
  selected_drops_channel: string | null;
  drops_auto_farm: DropsAutoFarmState;
  channels_runtime: Record<string, ChannelRuntimeState>;
  drops: DropProgressItem[];
  active_campaigns?: ActiveDropCampaign[];
  claimed_drops_history: ClaimedDropRecord[];
  stats: StatsStore;
  logs: LogEntry[];
  memory: MemoryMetrics;
  webview_reopen_count: number;
  radar_summary: RadarSummary;
  platform?: string;
  is_headless?: boolean;
}
