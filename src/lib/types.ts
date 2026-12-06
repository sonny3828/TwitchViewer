export type LanguageSetting = "auto" | "en" | "fr";
export type ResolvedLanguage = "en" | "fr";
export type WatchGoalAction = "notify_only" | "notify_and_switch";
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
}

export interface WatchingConfig {
  max_active_watching_slots: number;
  irc_chat_presence_enabled: boolean;
  prioritize_active_drops: boolean;
  prioritize_watch_streaks: boolean;
  auto_claim_bonus_chests: boolean;
  auto_claim_drops: boolean;
  auto_join_raids: boolean;
  auto_claim_moments: boolean;
  offline_points_refresh_secs: number;
  live_status_fallback_poll_secs: number;
}

export interface GiveawayConfig {
  enabled: boolean;
  auto_send_global: boolean;
  windows_notifications: boolean;
  command_prefix: string;
  detect_exact_short_keywords: boolean;
  min_unique_users: number;
  window_seconds: number;
  cooldown_minutes: number;
  jitter_min_ms: number;
  jitter_max_ms: number;
  blacklist: string[];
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

export interface AppConfig {
  schema_version: number;
  system: SystemConfig;
  watching: WatchingConfig;
  giveaways: GiveawayConfig;
  channels: ChannelConfig[];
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
  has_active_drops: boolean;
  points_balance: number | null;
  points_session_gain: number;
  points_updated_at: string | null;
  available_claim_id: string | null;
  session_watched_minutes: number;
  watch_goal_accumulated_minutes: number;
  watch_goal_completed: boolean;
  irc_joined: boolean;
  watching_since: number | null;
  watching_accumulated_secs: number;
  irc_since: number | null;
  irc_accumulated_secs: number;
  watch_streak_loan_active: boolean;
  watch_streak_watched_minutes: number;
  watch_streak_completed_broadcast_id: string | null;
}

export interface DropProgressItem {
  drop_id: string;
  drop_instance_id: string | null;
  campaign_id: string;
  campaign_name: string;
  game_id: string | null;
  game_name: string;
  benefit_name: string;
  image_url: string | null;
  current_minutes: number;
  required_minutes: number;
  is_claimed: boolean;
  end_at: string | null;
  allowed_channel_ids: string[];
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
}

export interface MemoryMetrics {
  working_set_mb: number;
  private_bytes_mb: number;
}

export interface AppSnapshot {
  config: AppConfig;
  resolved_language: ResolvedLanguage;
  paused: boolean;
  auth: AuthSummary;
  hermes_connected: boolean;
  irc_connected: boolean;
  channels_runtime: Record<string, ChannelRuntimeState>;
  drops: DropProgressItem[];
  claimed_drops_history: ClaimedDropRecord[];
  stats: StatsStore;
  logs: LogEntry[];
  memory: MemoryMetrics;
  webview_reopen_count: number;
}
