import { bridgeInvoke as invoke } from "./bridge";
import type {
  AppConfig,
  AppSnapshot,
  AuthSummary,
  ChannelConfig,
  DeviceCodeStart,
  DevicePollResult,
  DiscordTestResult,
  DiscordWebhookConfig,
  DropsAutoFarmState,
  ExternalNotificationsConfig,
  GiveawayConfig,
  LanguageSetting,
  LogEntry,
  MemoryMetrics,
  PatchNotesPayload,
  RadarCategoryConfig,
  RadarImportResult,
  RadarSnapshot,
  ReadTextFileResult,
  ResolvedLanguage,
  SlotSelectionMode,
  SystemConfig,
  TwitchCategorySuggestion,
  UpdateInfo,
  UpdaterStatusSnapshot,
  WatchGoalConfig,
  WatchingConfig,
  WebUiConfig,
  WebhookEventType,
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
  updateExternalNotificationsConfig: (config: ExternalNotificationsConfig) =>
    invoke<ExternalNotificationsConfig>("update_external_notifications_config", {
      config,
    }),
  testExternalNotifications: (config: ExternalNotificationsConfig) =>
    invoke<string>("test_external_notifications", { config }),
  updateWebUiConfig: (config: WebUiConfig) =>
    invoke<WebUiConfig>("update_web_ui_config", { config }),
  regenerateWebUiPassword: () =>
    invoke<WebUiConfig>("regenerate_web_ui_password"),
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
  exportConfigJsonString: () => invoke<string>("export_config_json_string"),
  importConfigJson: (path: string) =>
    invoke<AppConfig>("import_config_json", { path }),
  importConfigJsonString: (rawJson: string) =>
    invoke<AppConfig>("import_config_json_string", { rawJson }),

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
  setSlotSelectionMode: (mode: SlotSelectionMode) =>
    invoke<WatchingConfig>("set_slot_selection_mode", { mode }),
  assignWatchingSlot: (slot: 1 | 2, channelLogin: string | null) =>
    invoke<WatchingConfig>("assign_watching_slot", { slot, channelLogin }),
  selectDropsFocusChannel: (channelLogin: string) =>
    invoke<string>("select_drops_focus_channel", { channelLogin }),
  updateWatchingConfig: (watching: WatchingConfig) =>
    invoke<WatchingConfig>("update_watching_config", { watching }),
  updateGiveawayConfig: (giveaways: GiveawayConfig) =>
    invoke<GiveawayConfig>("update_giveaway_config", { giveaways }),
  refreshAllChannelsNow: () => invoke<number>("refresh_all_channels_now"),
  refreshDropsNow: () => invoke<number>("refresh_drops_now"),
  claimDropNow: (dropInstanceId: string) =>
    invoke<boolean>("claim_drop_now", { dropInstanceId }),
  startCampaignAutoFarm: (campaignId: string) =>
    invoke<DropsAutoFarmState>("start_campaign_auto_farm", { campaignId }),
  stopCampaignAutoFarm: () => invoke<void>("stop_campaign_auto_farm"),

  // Giveaways Radar (Anonymous sharded IRC + Public GQL)
  getRadarSnapshot: () => invoke<RadarSnapshot>("get_radar_snapshot"),
  setRadarEnabled: (enabled: boolean) =>
    invoke<boolean>("set_radar_enabled", { enabled }),
  updateRadarSettings: (
    maxOnlineChannels: number,
    windowsNotifications: boolean,
  ) =>
    invoke<void>("update_radar_settings", {
      maxOnlineChannels,
      windowsNotifications,
    }),
  readRadarTextFile: (path: string) =>
    invoke<ReadTextFileResult>("read_radar_text_file", { path }),
  importRadarChannels: (rawText: string, tag?: string | null) =>
    invoke<RadarImportResult>("import_radar_channels", {
      rawText,
      tag: tag ?? null,
    }),
  toggleRadarChannel: (login: string, enabled: boolean) =>
    invoke<void>("toggle_radar_channel", { login, enabled }),
  removeRadarChannel: (login: string) =>
    invoke<void>("remove_radar_channel", { login }),
  bulkRadarTagAction: (
    tag: string,
    action:
      | "enable_all"
      | "disable_all"
      | "rename_tag"
      | "delete_tag_only"
      | "delete_channels",
    newTag?: string | null,
  ) =>
    invoke<number>("bulk_radar_tag_action", {
      tag,
      action,
      newTag: newTag ?? null,
    }),
  searchRadarCategories: (query: string) =>
    invoke<TwitchCategorySuggestion[]>("search_radar_categories", { query }),
  upsertRadarCategory: (category: RadarCategoryConfig) =>
    invoke<RadarCategoryConfig>("upsert_radar_category", { category }),
  removeRadarCategory: (categoryId: string) =>
    invoke<void>("remove_radar_category", { categoryId }),
  clearRadarAlerts: () => invoke<void>("clear_radar_alerts"),
  ignoreRadarWord: (word: string) =>
    invoke<string>("ignore_radar_word", { word }),
  refreshRadarNow: () => invoke<void>("refresh_radar_now"),

  // In-App Updater & Patch Notes
  getUpdaterStatus: () => invoke<UpdaterStatusSnapshot>("get_updater_status"),
  checkForUpdatesNow: () => invoke<UpdateInfo | null>("check_for_updates_now"),
  downloadAndInstallUpdate: () => invoke<void>("download_and_install_update"),
  acknowledgeWhatsNew: () => invoke<void>("acknowledge_whats_new"),
  getCurrentPatchNotes: () =>
    invoke<PatchNotesPayload>("get_current_patch_notes"),

  // Multi-Channel Discord Webhooks
  upsertDiscordWebhook: (webhook: DiscordWebhookConfig) =>
    invoke<DiscordWebhookConfig>("upsert_discord_webhook", { webhook }),
  removeDiscordWebhook: (webhookId: string) =>
    invoke<void>("remove_discord_webhook", { webhookId }),
  toggleDiscordWebhook: (webhookId: string, enabled: boolean) =>
    invoke<void>("toggle_discord_webhook", { webhookId, enabled }),
  testDiscordWebhook: (
    webhook: DiscordWebhookConfig,
    eventType?: WebhookEventType | null,
  ) =>
    invoke<DiscordTestResult>("test_discord_webhook", {
      webhook,
      eventType: eventType ?? null,
    }),
};
