import { invoke } from "@tauri-apps/api/core";
import type {
  AppConfig,
  AppSnapshot,
  AuthSummary,
  ChannelConfig,
  DeviceCodeStart,
  DevicePollResult,
  GiveawayConfig,
  LanguageSetting,
  LogEntry,
  MemoryMetrics,
  ResolvedLanguage,
  SystemConfig,
  WatchGoalConfig,
  WatchingConfig,
} from "./types";

export const api = {
  // System & Lifecycle
  getFullSnapshot: () => invoke<AppSnapshot>("get_full_snapshot"),
  getLogs: () => invoke<LogEntry[]>("get_logs"),
  getMemoryMetrics: () => invoke<MemoryMetrics>("get_memory_metrics"),
  setPaused: (paused: boolean) => invoke<boolean>("set_paused", { paused }),
  setLanguage: (language: LanguageSetting) =>
    invoke<ResolvedLanguage>("set_language", { language }),
  updateSystemConfig: (system: SystemConfig) =>
    invoke<SystemConfig>("update_system_config", { system }),
  getAutostartStatus: () => invoke<boolean>("get_autostart_status"),
  sendTestGiveawayNotification: (
    channelLogin: string,
    command: string,
    uniqueUsers: number,
    autoSent: boolean,
  ) =>
    invoke<void>("send_test_giveaway_notification", {
      channelLogin,
      command,
      uniqueUsers,
      autoSent,
    }),
  simulateGiveawayDetection: (channelLogin: string, command: string) =>
    invoke<string>("simulate_giveaway_detection", {
      channelLogin,
      command,
    }),
  closeToTrayNow: () => invoke<void>("close_to_tray_now"),
  exportConfigJson: (path: string) =>
    invoke<void>("export_config_json", { path }),
  importConfigJson: (path: string) =>
    invoke<AppConfig>("import_config_json", { path }),

  // Twitch Auth
  startTwitchDeviceFlow: (customClientId?: string) =>
    invoke<DeviceCodeStart>("start_twitch_device_flow", {
      customClientId: customClientId ?? null,
    }),
  pollTwitchDeviceFlow: (deviceCode: string, clientId: string) =>
    invoke<DevicePollResult>("poll_twitch_device_flow", {
      deviceCode,
      clientId,
    }),
  importTwitchOauthToken: (rawToken: string) =>
    invoke<AuthSummary>("import_twitch_oauth_token", { rawToken }),
  validateSavedTwitchSession: () =>
    invoke<AuthSummary>("validate_saved_twitch_session"),
  logoutTwitch: () => invoke<void>("logout_twitch"),

  // Channels & Config
  addChannel: (login: string) => invoke<ChannelConfig>("add_channel", { login }),
  removeChannel: (channelId: string) =>
    invoke<void>("remove_channel", { channelId }),
  reorderChannels: (orderedChannelIds: string[]) =>
    invoke<ChannelConfig[]>("reorder_channels", { orderedChannelIds }),
  updateChannelSettings: (params: {
    channelId: string;
    enabled?: boolean;
    giveawayMonitor?: boolean;
    giveawayAutoSend?: boolean | null;
    watchGoal?: WatchGoalConfig | null;
    resetWatchGoalProgress?: boolean;
  }) => invoke<ChannelConfig>("update_channel_settings", params),
  updateWatchingConfig: (watching: WatchingConfig) =>
    invoke<WatchingConfig>("update_watching_config", { watching }),
  updateGiveawayConfig: (giveaways: GiveawayConfig) =>
    invoke<GiveawayConfig>("update_giveaway_config", { giveaways }),
  refreshAllChannelsNow: () => invoke<number>("refresh_all_channels_now"),
  refreshDropsNow: () => invoke<number>("refresh_drops_now"),
  claimDropNow: (dropInstanceId: string) =>
    invoke<boolean>("claim_drop_now", { dropInstanceId }),
};
