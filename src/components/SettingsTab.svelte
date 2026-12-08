<script lang="ts">
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { api } from "../lib/api";
  import {
    bridgeCopyText,
    bridgeDownloadTextFile,
    bridgeOpenUrl,
    bridgePickTextFile,
    isTauri,
  } from "../lib/bridge";
  import { appStore } from "../lib/store.svelte";
  import { i18n, t } from "../i18n/index.svelte";
  import DiscordWebhookModal from "./DiscordWebhookModal.svelte";
  import type {
    DiscordWebhookConfig,
    DropsConflictPolicy,
    ExternalNotificationsConfig,
    GiveawayConfig,
    LanguageSetting,
    SystemConfig,
    WatchingConfig,
    WebUiConfig,
    WebhookEventType,
  } from "../lib/types";
  import type { TranslationKey } from "../i18n/en";

  const snapshot = $derived(appStore.snapshot);
  const isLinuxHost = $derived((snapshot?.platform ?? "windows") !== "windows");
  const isWindowsDesktop = $derived(
    (snapshot?.platform ?? "windows") === "windows" && !snapshot?.is_headless,
  );

  let dropsApiKeyDraft = $state("");
  let dropsApiKeyDirty = $state(false);
  let dropsApiKeyShow = $state(false);

  $effect(() => {
    const savedKey = snapshot?.config.watching.drops_catalog_api_key ?? "";
    if (!dropsApiKeyDirty) {
      dropsApiKeyDraft = savedKey;
    }
  });

  let newBlacklistItem = $state("");
  let newPriorityKw = $state("");
  let newStopword = $state("");
  let showStopwords = $state(false);
  let simChannel = $state("twitch");
  let simCommand = $state("!giveaway");
  let simulating = $state(false);
  let checkingUpdates = $state(false);

  // Discord Webhooks UI state
  let showWebhookModal = $state(false);
  let editingWebhook = $state<DiscordWebhookConfig | null>(null);
  let revealedWebhookIds = $state<Record<string, boolean>>({});
  let testingWebhookId = $state<string | null>(null);
  let webhookTestResult = $state<Record<string, { ok: boolean; msg: string }>>(
    {},
  );

  // External Mobile Push Notifications (ntfy) UI state
  const DEFAULT_PUSH_CFG: ExternalNotificationsConfig = {
    ntfy_enabled: false,
    ntfy_server_url: "https://ntfy.sh",
    ntfy_topic: "",
    ntfy_token: null,
    notify_giveaway_detected: true,
    notify_giveaway_joined: true,
    notify_giveaway_won: true,
    notify_drop_claimed: true,
  };
  let pushOpen = $state(false);
  let pushDirty = $state(false);
  let pushDraft = $state<ExternalNotificationsConfig>({ ...DEFAULT_PUSH_CFG });
  let pushShowToken = $state(false);
  let pushSaving = $state(false);
  let pushTesting = $state(false);
  let pushFeedback = $state<{ ok: boolean; msg: string } | null>(null);

  // Built-in Remote Web Interface (--web-ui) UI state
  const DEFAULT_WEB_UI_CFG: WebUiConfig = {
    web_ui_enabled: false,
    web_ui_port: 8787,
    web_ui_bind: "127.0.0.1",
    web_ui_password: "",
  };
  let webUiOpen = $state(false);
  let webUiDirty = $state(false);
  let webUiDraft = $state<WebUiConfig>({ ...DEFAULT_WEB_UI_CFG });
  let webUiShowPassword = $state(false);
  let webUiSaving = $state(false);
  let webUiRegenerating = $state(false);

  $effect(() => {
    const ext = snapshot?.config.external_notifications;
    if (ext && !pushDirty) {
      pushDraft = { ...DEFAULT_PUSH_CFG, ...ext };
      if (ext.ntfy_enabled) {
        pushOpen = true;
      }
    }
  });

  $effect(() => {
    const w = snapshot?.config.web_ui;
    if (w && !webUiDirty) {
      webUiDraft = { ...DEFAULT_WEB_UI_CFG, ...w };
      if (w.web_ui_enabled || !isTauri) {
        webUiOpen = true;
      }
    }
  });

  const pushAnyEnabled = $derived(pushDraft.ntfy_enabled);
  const webUiActive = $derived(webUiDraft.web_ui_enabled || !isTauri);
  const webUiUrl = $derived(
    !isTauri && typeof window !== "undefined"
      ? window.location.origin
      : `http://${webUiDraft.web_ui_bind || "127.0.0.1"}:${webUiDraft.web_ui_port || 8787}`,
  );

  async function savePushConfig(next: ExternalNotificationsConfig = pushDraft) {
    pushSaving = true;
    pushFeedback = null;
    try {
      const saved = await api.updateExternalNotificationsConfig({
        ...next,
        ntfy_token: next.ntfy_token?.trim() ? next.ntfy_token.trim() : null,
      });
      pushDraft = { ...DEFAULT_PUSH_CFG, ...saved };
      pushDirty = false;
      await appStore.refresh();
      appStore.notify(t("settings.push.toast_saved"));
    } catch (e) {
      appStore.setError(e);
    } finally {
      pushSaving = false;
    }
  }

  async function testPushConfig() {
    pushTesting = true;
    pushFeedback = null;
    try {
      const msg = await api.testExternalNotifications({
        ...pushDraft,
        ntfy_token: pushDraft.ntfy_token?.trim()
          ? pushDraft.ntfy_token.trim()
          : null,
      });
      pushFeedback = { ok: true, msg };
    } catch (e) {
      pushFeedback = { ok: false, msg: String(e) };
    } finally {
      pushTesting = false;
    }
  }

  async function saveWebUiConfig(next: WebUiConfig = webUiDraft) {
    webUiSaving = true;
    try {
      const saved = await api.updateWebUiConfig({
        ...next,
        web_ui_port: Math.min(65535, Math.max(1024, Number(next.web_ui_port) || 8787)),
      });
      webUiDraft = { ...DEFAULT_WEB_UI_CFG, ...saved };
      webUiDirty = false;
      if (saved.web_ui_enabled) webUiOpen = true;
      await appStore.refresh();
      appStore.notify(t("settings.webui.toast_saved"));
    } catch (e) {
      appStore.setError(e);
    } finally {
      webUiSaving = false;
    }
  }

  async function handleRegenerateWebUiPassword() {
    webUiRegenerating = true;
    try {
      const saved = await api.regenerateWebUiPassword();
      webUiDraft = { ...DEFAULT_WEB_UI_CFG, ...saved };
      webUiDirty = false;
      webUiShowPassword = true;
      await appStore.refresh();
      appStore.notify(t("settings.webui.toast_regen"));
    } catch (e) {
      appStore.setError(e);
    } finally {
      webUiRegenerating = false;
    }
  }

  async function copyToClipboard(text: string) {
    try {
      await bridgeCopyText(text);
      appStore.notify(t("settings.webui.toast_copied"));
    } catch (e) {
      appStore.setError(e);
    }
  }

  function maskWebhookUrl(url: string): string {
    const idx = url.indexOf("/webhooks/");
    if (idx === -1) return "••••••••";
    const prefix = url.slice(0, idx + "/webhooks/".length);
    const rest = url.slice(idx + "/webhooks/".length);
    const id = rest.split("/")[0] ?? "";
    return `${prefix}${id.slice(0, 6)}…/••••••••`;
  }

  function eventLabelKey(ev: WebhookEventType): TranslationKey {
    return `discord.ev.${ev}` as TranslationKey;
  }

  async function toggleWebhook(wh: DiscordWebhookConfig) {
    try {
      await api.toggleDiscordWebhook(wh.id, !wh.enabled);
      await appStore.refresh();
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function removeWebhook(wh: DiscordWebhookConfig) {
    try {
      await api.removeDiscordWebhook(wh.id);
      await appStore.refresh();
      appStore.notify(t("discord.toast.removed"));
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function testWebhookCard(wh: DiscordWebhookConfig) {
    testingWebhookId = wh.id;
    try {
      const res = await api.testDiscordWebhook(wh);
      webhookTestResult = {
        ...webhookTestResult,
        [wh.id]: { ok: true, msg: res.message },
      };
    } catch (e) {
      webhookTestResult = {
        ...webhookTestResult,
        [wh.id]: { ok: false, msg: String(e) },
      };
    } finally {
      testingWebhookId = null;
    }
  }

  const updater = $derived(appStore.updater);

  async function handleCheckUpdates() {
    checkingUpdates = true;
    try {
      const info = await api.checkForUpdatesNow();
      await appStore.refreshUpdater();
      if (info) {
        appStore.updateBannerDismissed = false;
        appStore.notify(
          t("updater.toast.found", {
            version: info.latest_version,
            count: info.versions_behind,
          }),
        );
      } else {
        appStore.notify(
          t("updater.toast.up_to_date", {
            version: updater?.current_version ?? "",
          }),
        );
      }
    } catch (e) {
      appStore.setError(e);
    } finally {
      checkingUpdates = false;
    }
  }

  async function handleOpenCurrentNotes() {
    try {
      const notes = await api.getCurrentPatchNotes();
      appStore.openPatchNotes(notes, false);
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function changeLanguage(language: LanguageSetting) {
    try {
      const resolved = await api.setLanguage(language);
      i18n.setLanguage(resolved);
      await appStore.refresh();
      appStore.notify(t("settings.toast.language_saved"));
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function patchSystem(patch: Partial<SystemConfig>) {
    if (!snapshot) return;
    try {
      await api.updateSystemConfig({ ...snapshot.config.system, ...patch });
      await appStore.refresh();
      appStore.notify(t("settings.toast.system_saved"));
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function patchWatching(patch: Partial<WatchingConfig>) {
    if (!snapshot) return;
    try {
      await api.updateWatchingConfig({ ...snapshot.config.watching, ...patch });
      appStore.notify(t("settings.toast.watching_saved"));
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function saveDropsCatalogApiKey() {
    if (!snapshot) return;
    const trimmed = dropsApiKeyDraft.trim();
    await patchWatching({
      drops_catalog_api_key: trimmed ? trimmed : null,
    });
    dropsApiKeyDirty = false;
    await appStore.refresh();
  }

  async function patchGiveaways(patch: Partial<GiveawayConfig>) {
    if (!snapshot) return;
    try {
      await api.updateGiveawayConfig({
        ...snapshot.config.giveaways,
        ...patch,
      });
      appStore.notify(t("settings.toast.giveaways_saved"));
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function addBlacklistCmd() {
    if (!snapshot) return;
    const raw = newBlacklistItem.trim().toLowerCase();
    if (!raw) return;
    if (snapshot.config.giveaways.blacklist.includes(raw)) {
      newBlacklistItem = "";
      return;
    }
    await patchGiveaways({
      blacklist: [...snapshot.config.giveaways.blacklist, raw],
    });
    newBlacklistItem = "";
  }

  async function removeBlacklistCmd(cmd: string) {
    if (!snapshot) return;
    await patchGiveaways({
      blacklist: snapshot.config.giveaways.blacklist.filter((c) => c !== cmd),
    });
  }

  async function addPriorityKw() {
    if (!snapshot) return;
    const raw = newPriorityKw.trim().toLowerCase();
    if (!raw) return;
    if (snapshot.config.giveaways.priority_keywords.includes(raw)) {
      newPriorityKw = "";
      return;
    }
    await patchGiveaways({
      priority_keywords: [...snapshot.config.giveaways.priority_keywords, raw],
    });
    newPriorityKw = "";
  }

  async function removePriorityKw(kw: string) {
    if (!snapshot) return;
    await patchGiveaways({
      priority_keywords: snapshot.config.giveaways.priority_keywords.filter(
        (w) => w !== kw,
      ),
    });
  }

  async function addStopword() {
    if (!snapshot) return;
    const raw = newStopword.trim().toLowerCase();
    if (!raw) return;
    if (snapshot.config.giveaways.plain_stopwords.includes(raw)) {
      newStopword = "";
      return;
    }
    await patchGiveaways({
      plain_stopwords: [...snapshot.config.giveaways.plain_stopwords, raw],
    });
    newStopword = "";
  }

  async function removeStopword(word: string) {
    if (!snapshot) return;
    await patchGiveaways({
      plain_stopwords: snapshot.config.giveaways.plain_stopwords.filter(
        (w) => w !== word,
      ),
    });
  }

  async function runGiveawaySimulation() {
    simulating = true;
    try {
      const msg = await api.simulateGiveawayDetection(simChannel, simCommand);
      appStore.notify(msg);
    } catch (e) {
      appStore.setError(e);
    } finally {
      simulating = false;
    }
  }

  async function exportConfig() {
    try {
      if (isTauri) {
        const path = await save({
          defaultPath: "twitchviewer-config.json",
          filters: [{ name: "JSON", extensions: ["json"] }],
        });
        if (path) {
          await api.exportConfigJson(path);
          appStore.notify(t("settings.toast.exported", { path }));
        }
      } else {
        const rawJson = await api.exportConfigJsonString();
        bridgeDownloadTextFile(
          "twitchviewer-config.json",
          rawJson,
          "application/json;charset=utf-8",
        );
        appStore.notify(t("settings.toast.exported_download"));
      }
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function importConfig() {
    try {
      if (isTauri) {
        const path = await open({
          multiple: false,
          filters: [{ name: "JSON", extensions: ["json"] }],
        });
        if (typeof path === "string") {
          await api.importConfigJson(path);
          await appStore.refresh();
          appStore.notify(t("settings.toast.imported"));
        }
      } else {
        const picked = await bridgePickTextFile(".json,application/json");
        if (picked) {
          await api.importConfigJsonString(picked.content);
          await appStore.refresh();
          appStore.notify(t("settings.toast.imported"));
        }
      }
    } catch (e) {
      appStore.setError(e);
    }
  }
</script>

{#if snapshot}
  <section class="settings-tab">
    <!-- 1. Language, System & Tray -->
    <div class="card">
      <h2>
        {isWindowsDesktop
          ? t("settings.system.title")
          : t("settings.system.title_linux")}
      </h2>

      <div class="field-row lang-row">
        <label>
          <span>{t("settings.language.label")}</span>
          <select
            value={snapshot.config.system.language}
            onchange={(e) =>
              changeLanguage(e.currentTarget.value as LanguageSetting)}
          >
            <option value="auto">{t("settings.language.auto")}</option>
            <option value="en">{t("settings.language.en")}</option>
            <option value="fr">{t("settings.language.fr")}</option>
          </select>
        </label>
      </div>

      {#if isWindowsDesktop}
        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.system.autostart}
            onchange={(e) =>
              patchSystem({ autostart: e.currentTarget.checked })}
          />
          <span>{t("settings.system.autostart")}</span>
        </label>
        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.system.start_minimized_to_tray}
            onchange={(e) =>
              patchSystem({
                start_minimized_to_tray: e.currentTarget.checked,
              })}
          />
          <span>{t("settings.system.start_min")}</span>
        </label>
        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.system.close_to_tray}
            onchange={(e) =>
              patchSystem({ close_to_tray: e.currentTarget.checked })}
          />
          <span>{t("settings.system.close_tray")}</span>
        </label>
      {/if}

      <div class="debug-toggle-block">
        <label class="toggle">
          <input
            type="checkbox"
            checked={Boolean(snapshot.config.system.debug_mode)}
            onchange={(e) =>
              patchSystem({ debug_mode: e.currentTarget.checked })}
          />
          <span>{t("settings.system.debug_mode")}</span>
        </label>
        <p class="sub debug-desc">{t("settings.system.debug_mode_desc")}</p>
      </div>
    </div>

    <!-- 2. 2-Tier Architecture -->
    <div class="card">
      <h2>{t("settings.watching.title")}</h2>
      <p class="sub">
        {t("settings.watching.desc_tier1")}<br />
        {t("settings.watching.desc_tier2")}
      </p>

      <div class="field-row">
        <label>
          <span>{t("settings.watching.slots_label")}</span>
          <select
            value={String(snapshot.config.watching.max_active_watching_slots)}
            onchange={(e) =>
              patchWatching({
                max_active_watching_slots: Number(e.currentTarget.value) || 2,
              })}
          >
            <option value="2">{t("settings.watching.slots_2")}</option>
            <option value="1">{t("settings.watching.slots_1")}</option>
          </select>
        </label>

        <label>
          <span>{t("settings.watching.drops_conflict_label")}</span>
          <select
            value={snapshot.config.watching.drops_conflict_policy ?? "ask"}
            onchange={(e) =>
              patchWatching({
                drops_conflict_policy: e.currentTarget
                  .value as DropsConflictPolicy,
              })}
          >
            <option value="ask">
              {t("settings.watching.drops_conflict_ask")}
            </option>
            <option value="auto_slot_1">
              {t("settings.watching.drops_conflict_auto_slot1")}
            </option>
          </select>
        </label>

        <label>
          <span>{t("settings.watching.offline_refresh")}</span>
          <input
            type="number"
            min="60"
            max="3600"
            value={snapshot.config.watching.offline_points_refresh_secs}
            onchange={(e) =>
              patchWatching({
                offline_points_refresh_secs: Math.max(
                  60,
                  Number(e.currentTarget.value) || 600,
                ),
              })}
          />
        </label>

        <label>
          <span>{t("settings.watching.live_poll")}</span>
          <input
            type="number"
            min="30"
            max="600"
            value={snapshot.config.watching.live_status_fallback_poll_secs}
            onchange={(e) =>
              patchWatching({
                live_status_fallback_poll_secs: Math.max(
                  30,
                  Number(e.currentTarget.value) || 120,
                ),
              })}
          />
        </label>
      </div>

      <div class="toggle-grid">
        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.irc_chat_presence_enabled}
            onchange={(e) =>
              patchWatching({
                irc_chat_presence_enabled: e.currentTarget.checked,
              })}
          />
          <span>{t("settings.watching.irc_presence")}</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.prioritize_active_drops}
            onchange={(e) =>
              patchWatching({
                prioritize_active_drops: e.currentTarget.checked,
              })}
          />
          <span>{t("settings.watching.prio_drops")}</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.prioritize_watch_streaks}
            onchange={(e) =>
              patchWatching({
                prioritize_watch_streaks: e.currentTarget.checked,
              })}
          />
          <span>{t("settings.watching.prio_streak")}</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.prioritize_subscribed}
            onchange={(e) =>
              patchWatching({
                prioritize_subscribed: e.currentTarget.checked,
              })}
          />
          <span>{t("settings.watching.prio_sub")}</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.auto_claim_bonus_chests}
            onchange={(e) =>
              patchWatching({
                auto_claim_bonus_chests: e.currentTarget.checked,
              })}
          />
          <span>{t("settings.watching.auto_bonus")}</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.auto_claim_drops}
            onchange={(e) =>
              patchWatching({ auto_claim_drops: e.currentTarget.checked })}
          />
          <span>{t("settings.watching.auto_drops")}</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.auto_join_raids}
            onchange={(e) =>
              patchWatching({ auto_join_raids: e.currentTarget.checked })}
          />
          <span>{t("settings.watching.auto_raids")}</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.auto_claim_moments}
            onchange={(e) =>
              patchWatching({ auto_claim_moments: e.currentTarget.checked })}
          />
          <span>{t("settings.watching.auto_moments")}</span>
        </label>
      </div>

      <div class="debug-toggle-block">
        <div class="field-row">
          <label>
            <span>{t("settings.watching.drops_api_key_label")}</span>
            <div class="secret-row">
              <input
                type={dropsApiKeyShow ? "text" : "password"}
                placeholder={t("settings.watching.drops_api_key_ph")}
                value={dropsApiKeyDraft}
                oninput={(e) => {
                  dropsApiKeyDraft = e.currentTarget.value;
                  dropsApiKeyDirty = true;
                }}
              />
              <button
                type="button"
                class="small"
                onclick={() => (dropsApiKeyShow = !dropsApiKeyShow)}
              >
                {dropsApiKeyShow
                  ? t("settings.webui.btn_hide")
                  : t("settings.webui.btn_show")}
              </button>
              <button
                type="button"
                class="primary small"
                onclick={saveDropsCatalogApiKey}
              >
                {t("settings.watching.drops_api_key_save")}
              </button>
              <button
                type="button"
                class="small"
                onclick={() => bridgeOpenUrl("https://dropsalerts.com/dashboard")}
              >
                dropsalerts.com ↗
              </button>
            </div>
          </label>
        </div>
        <p class="sub debug-desc">{t("settings.watching.drops_api_key_hint")}</p>
      </div>
    </div>

    <!-- 3. Giveaways & Notifications -->
    <div class="card">
      <h2>
        {isWindowsDesktop
          ? t("settings.gw.title")
          : t("settings.gw.title_linux")}
      </h2>

      <div class="toggle-grid">
        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.giveaways.enabled}
            onchange={(e) =>
              patchGiveaways({ enabled: e.currentTarget.checked })}
          />
          <span>{t("settings.gw.enabled")}</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.giveaways.auto_send_global}
            onchange={(e) =>
              patchGiveaways({ auto_send_global: e.currentTarget.checked })}
          />
          <span>{t("settings.gw.auto_send")}</span>
        </label>

        {#if isWindowsDesktop}
          <label class="toggle">
            <input
              type="checkbox"
              checked={snapshot.config.giveaways.windows_notifications}
              onchange={(e) =>
                patchGiveaways({
                  windows_notifications: e.currentTarget.checked,
                })}
            />
            <span>{t("settings.gw.win_notifs")}</span>
          </label>
        {/if}

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.giveaways.detect_exact_short_keywords}
            onchange={(e) =>
              patchGiveaways({
                detect_exact_short_keywords: e.currentTarget.checked,
              })}
          />
          <span>{t("settings.gw.exact_kw")}</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.giveaways.auto_send_plain_words}
            onchange={(e) =>
              patchGiveaways({
                auto_send_plain_words: e.currentTarget.checked,
              })}
          />
          <span>{t("settings.gw.auto_send_plain")}</span>
        </label>
      </div>

      <div class="field-row">
        <label>
          <span>{t("settings.gw.prefix")}</span>
          <input
            type="text"
            maxlength="3"
            value={snapshot.config.giveaways.command_prefix}
            onchange={(e) =>
              patchGiveaways({
                command_prefix: e.currentTarget.value.trim() || "!",
              })}
          />
        </label>

        <label>
          <span>{t("settings.gw.threshold")}</span>
          <input
            type="number"
            min="2"
            max="100"
            value={snapshot.config.giveaways.min_unique_users}
            onchange={(e) =>
              patchGiveaways({
                min_unique_users: Math.max(2, Number(e.currentTarget.value) || 8),
              })}
          />
        </label>

        <label>
          <span>{t("settings.gw.window")}</span>
          <input
            type="number"
            min="5"
            max="300"
            value={snapshot.config.giveaways.window_seconds}
            onchange={(e) =>
              patchGiveaways({
                window_seconds: Math.max(5, Number(e.currentTarget.value) || 45),
              })}
          />
        </label>

        <label>
          <span>{t("settings.gw.plain_threshold")}</span>
          <input
            type="number"
            min="2"
            max="100"
            value={snapshot.config.giveaways.plain_min_unique_users}
            onchange={(e) =>
              patchGiveaways({
                plain_min_unique_users: Math.max(
                  2,
                  Number(e.currentTarget.value) || 12,
                ),
              })}
          />
        </label>

        <label>
          <span>{t("settings.gw.plain_window")}</span>
          <input
            type="number"
            min="5"
            max="300"
            value={snapshot.config.giveaways.plain_window_seconds}
            onchange={(e) =>
              patchGiveaways({
                plain_window_seconds: Math.max(
                  5,
                  Number(e.currentTarget.value) || 35,
                ),
              })}
          />
        </label>

        <label>
          <span>{t("settings.gw.mod_boost_threshold")}</span>
          <input
            type="number"
            min="2"
            max="100"
            value={snapshot.config.giveaways.mod_boost_min_unique_users}
            onchange={(e) =>
              patchGiveaways({
                mod_boost_min_unique_users: Math.max(
                  2,
                  Number(e.currentTarget.value) || 7,
                ),
              })}
          />
        </label>

        <label>
          <span>{t("settings.gw.cooldown")}</span>
          <input
            type="number"
            min="1"
            max="180"
            value={snapshot.config.giveaways.cooldown_minutes}
            onchange={(e) =>
              patchGiveaways({
                cooldown_minutes: Math.max(1, Number(e.currentTarget.value) || 15),
              })}
          />
        </label>

        <label>
          <span>{t("settings.gw.jitter_min")}</span>
          <input
            type="number"
            min="500"
            max="30000"
            step="500"
            value={snapshot.config.giveaways.jitter_min_ms}
            onchange={(e) =>
              patchGiveaways({
                jitter_min_ms: Math.max(500, Number(e.currentTarget.value) || 2000),
              })}
          />
        </label>

        <label>
          <span>{t("settings.gw.jitter_max")}</span>
          <input
            type="number"
            min="500"
            max="60000"
            step="500"
            value={snapshot.config.giveaways.jitter_max_ms}
            onchange={(e) =>
              patchGiveaways({
                jitter_max_ms: Math.max(500, Number(e.currentTarget.value) || 7000),
              })}
          />
        </label>
      </div>

      <div class="sim-box">
        <span class="sub">
          <strong>
            {isWindowsDesktop
              ? t("settings.gw.sim_title")
              : t("settings.gw.sim_title_linux")}
          </strong>
          {t("settings.gw.sim_desc", {
            count: snapshot.config.giveaways.min_unique_users,
          })}
        </span>
        <div class="sim-row">
          <input
            type="text"
            placeholder={t("settings.gw.sim_channel")}
            bind:value={simChannel}
          />
          <input
            type="text"
            placeholder={t("settings.gw.sim_command")}
            bind:value={simCommand}
          />
          <button
            class="primary"
            disabled={simulating}
            onclick={runGiveawaySimulation}
          >
            {simulating
              ? t("settings.gw.sim_busy")
              : isWindowsDesktop
                ? t("settings.gw.sim_btn")
                : t("settings.gw.sim_btn_linux")}
          </button>
        </div>
      </div>

      <div class="blacklist-block">
        <span class="sub">
          {t("settings.gw.blacklist_title", {
            count: snapshot.config.giveaways.blacklist.length,
          })}
        </span>
        <div class="bl-add">
          <input
            type="text"
            placeholder={t("settings.gw.blacklist_placeholder")}
            bind:value={newBlacklistItem}
            onkeydown={(e) => e.key === "Enter" && addBlacklistCmd()}
          />
          <button onclick={addBlacklistCmd}>{t("settings.gw.blacklist_add")}</button>
        </div>
        <div class="tag-list">
          {#each snapshot.config.giveaways.blacklist as cmd (cmd)}
            <span class="tag-chip">
              {cmd}
              <button class="tag-x" onclick={() => removeBlacklistCmd(cmd)}>×</button>
            </span>
          {/each}
        </div>
      </div>

      <div class="blacklist-block">
        <span class="sub">
          {t("settings.gw.priority_kw_title", {
            count: snapshot.config.giveaways.priority_keywords.length,
          })}
        </span>
        <div class="bl-add">
          <input
            type="text"
            placeholder={t("settings.gw.priority_kw_placeholder")}
            bind:value={newPriorityKw}
            onkeydown={(e) => e.key === "Enter" && addPriorityKw()}
          />
          <button onclick={addPriorityKw}>{t("settings.gw.blacklist_add")}</button>
        </div>
        <div class="tag-list">
          {#each snapshot.config.giveaways.priority_keywords as kw (kw)}
            <span class="tag-chip">
              {kw}
              <button class="tag-x" onclick={() => removePriorityKw(kw)}>×</button>
            </span>
          {/each}
        </div>
      </div>

      <div class="blacklist-block">
        <div class="bl-add">
          <span class="sub">
            {t("settings.gw.stopwords_title", {
              count: snapshot.config.giveaways.plain_stopwords.length,
            })}
          </span>
          <button class="small" onclick={() => (showStopwords = !showStopwords)}>
            {showStopwords
              ? t("settings.gw.stopwords_toggle_hide")
              : t("settings.gw.stopwords_toggle_show")}
          </button>
        </div>
        {#if showStopwords}
          <div class="bl-add">
            <input
              type="text"
              placeholder={t("settings.gw.stopwords_placeholder")}
              bind:value={newStopword}
              onkeydown={(e) => e.key === "Enter" && addStopword()}
            />
            <button onclick={addStopword}>{t("settings.gw.blacklist_add")}</button>
          </div>
          <div class="tag-list">
            {#each snapshot.config.giveaways.plain_stopwords as w (w)}
              <span class="tag-chip">
                {w}
                <button class="tag-x" onclick={() => removeStopword(w)}>×</button>
              </span>
            {/each}
          </div>
        {/if}
      </div>
    </div>

    <!-- 4. External Mobile Push Notifications (ntfy & Simple Discord Webhook — Opt-In) -->
    <div class="card">
      <div class="card-head-row">
        <div>
          <div class="title-with-pill">
            <h2>{t("settings.push.title")}</h2>
            <span class="opt-pill" class:active={pushAnyEnabled}>
              {pushAnyEnabled
                ? t("settings.push.status_on")
                : t("settings.push.status_off")}
            </span>
          </div>
          <p class="sub">{t("settings.push.desc")}</p>
        </div>
        <button class="small" onclick={() => (pushOpen = !pushOpen)}>
          {pushOpen ? t("settings.push.collapse") : t("settings.push.expand")}
        </button>
      </div>

      {#if pushOpen}
        <div class="opt-section">
          <label class="toggle">
            <input
              type="checkbox"
              checked={pushDraft.ntfy_enabled}
              onchange={(e) => {
                pushDraft = {
                  ...pushDraft,
                  ntfy_enabled: e.currentTarget.checked,
                };
                savePushConfig(pushDraft);
              }}
            />
            <span>{t("settings.push.ntfy_enable")}</span>
          </label>

          {#if pushDraft.ntfy_enabled}
            <div class="opt-subbox">
              <div class="field-row">
                <label>
                  <span>{t("settings.push.ntfy_server")}</span>
                  <input
                    type="url"
                    placeholder="https://ntfy.sh"
                    value={pushDraft.ntfy_server_url}
                    oninput={(e) => {
                      pushDraft = {
                        ...pushDraft,
                        ntfy_server_url: e.currentTarget.value,
                      };
                      pushDirty = true;
                    }}
                  />
                </label>
                <label>
                  <span>{t("settings.push.ntfy_topic")}</span>
                  <input
                    type="text"
                    placeholder={t("settings.push.ntfy_topic_ph")}
                    value={pushDraft.ntfy_topic}
                    oninput={(e) => {
                      pushDraft = {
                        ...pushDraft,
                        ntfy_topic: e.currentTarget.value,
                      };
                      pushDirty = true;
                    }}
                  />
                </label>
              </div>
              <div class="field-row">
                <label>
                  <span>{t("settings.push.ntfy_token")}</span>
                  <div class="secret-row">
                    <input
                      type={pushShowToken ? "text" : "password"}
                      placeholder={t("settings.push.ntfy_token_ph")}
                      value={pushDraft.ntfy_token ?? ""}
                      oninput={(e) => {
                        pushDraft = {
                          ...pushDraft,
                          ntfy_token: e.currentTarget.value || null,
                        };
                        pushDirty = true;
                      }}
                    />
                    <button
                      type="button"
                      class="small"
                      onclick={() => (pushShowToken = !pushShowToken)}
                    >
                      {pushShowToken
                        ? t("settings.webui.btn_hide")
                        : t("settings.webui.btn_show")}
                    </button>
                  </div>
                </label>
              </div>

              <span class="sub"><strong>{t("settings.push.events_title")}</strong></span>
              <div class="toggle-grid">
                <label class="toggle">
                  <input
                    type="checkbox"
                    checked={pushDraft.notify_giveaway_detected}
                    onchange={(e) => {
                      pushDraft = {
                        ...pushDraft,
                        notify_giveaway_detected: e.currentTarget.checked,
                      };
                      savePushConfig(pushDraft);
                    }}
                  />
                  <span>{t("settings.push.ev_gw_detected")}</span>
                </label>
                <label class="toggle">
                  <input
                    type="checkbox"
                    checked={pushDraft.notify_giveaway_joined}
                    onchange={(e) => {
                      pushDraft = {
                        ...pushDraft,
                        notify_giveaway_joined: e.currentTarget.checked,
                      };
                      savePushConfig(pushDraft);
                    }}
                  />
                  <span>{t("settings.push.ev_gw_joined")}</span>
                </label>
                <label class="toggle">
                  <input
                    type="checkbox"
                    checked={pushDraft.notify_giveaway_won}
                    onchange={(e) => {
                      pushDraft = {
                        ...pushDraft,
                        notify_giveaway_won: e.currentTarget.checked,
                      };
                      savePushConfig(pushDraft);
                    }}
                  />
                  <span>{t("settings.push.ev_gw_won")}</span>
                </label>
                <label class="toggle">
                  <input
                    type="checkbox"
                    checked={pushDraft.notify_drop_claimed}
                    onchange={(e) => {
                      pushDraft = {
                        ...pushDraft,
                        notify_drop_claimed: e.currentTarget.checked,
                      };
                      savePushConfig(pushDraft);
                    }}
                  />
                  <span>{t("settings.push.ev_drop_claimed")}</span>
                </label>
              </div>

              <div class="btn-row">
                <button
                  class="primary"
                  disabled={pushSaving}
                  onclick={() => savePushConfig(pushDraft)}
                >
                  {t("settings.push.btn_save")}
                </button>
                <button
                  disabled={pushTesting}
                  onclick={testPushConfig}
                >
                  {pushTesting
                    ? t("settings.push.btn_testing")
                    : t("settings.push.btn_test")}
                </button>
              </div>

              {#if pushFeedback}
                <div
                  class="wh-feedback"
                  class:ok={pushFeedback.ok}
                  class:err={!pushFeedback.ok}
                >
                  {pushFeedback.msg}
                </div>
              {/if}
            </div>
          {/if}
        </div>
      {/if}
    </div>

    <!-- 5. Remote Web Interface (--web-ui — Opt-In) -->
    <div class="card">
      <div class="card-head-row">
        <div>
          <div class="title-with-pill">
            <h2>{t("settings.webui.title")}</h2>
            <span class="opt-pill" class:active={webUiActive}>
              {webUiActive
                ? t("settings.webui.status_on", { url: webUiUrl })
                : t("settings.webui.status_off")}
            </span>
          </div>
          <p class="sub">{t("settings.webui.desc")}</p>
        </div>
        <button class="small" onclick={() => (webUiOpen = !webUiOpen)}>
          {webUiOpen ? t("settings.push.collapse") : t("settings.push.expand")}
        </button>
      </div>

      {#if webUiOpen}
        <div class="opt-section">
          <label class="toggle">
            <input
              type="checkbox"
              checked={webUiDraft.web_ui_enabled}
              onchange={(e) => {
                webUiDraft = {
                  ...webUiDraft,
                  web_ui_enabled: e.currentTarget.checked,
                };
                saveWebUiConfig(webUiDraft);
              }}
            />
            <span>{t("settings.webui.enable")}</span>
          </label>

          {#if !webUiActive}
            <p class="sub">{t("settings.webui.off_note")}</p>
          {:else}
            <div class="opt-subbox">
              <div class="webui-url-bar">
                <code class="webui-url">{webUiUrl}</code>
                <button
                  type="button"
                  class="small"
                  onclick={() => copyToClipboard(webUiUrl)}
                >
                  {t("settings.webui.btn_copy_url")}
                </button>
              </div>

              <div class="field-row">
                <label>
                  <span>{t("settings.webui.bind_label")}</span>
                  <select
                    value={webUiDraft.web_ui_bind === "0.0.0.0"
                      ? "0.0.0.0"
                      : "127.0.0.1"}
                    onchange={(e) => {
                      webUiDraft = {
                        ...webUiDraft,
                        web_ui_bind: e.currentTarget.value,
                      };
                      webUiDirty = true;
                    }}
                  >
                    <option value="127.0.0.1">
                      {t("settings.webui.bind_local")}
                    </option>
                    <option value="0.0.0.0">
                      {t("settings.webui.bind_all")}
                    </option>
                  </select>
                </label>

                <label>
                  <span>{t("settings.webui.port_label")}</span>
                  <input
                    type="number"
                    min="1024"
                    max="65535"
                    value={webUiDraft.web_ui_port}
                    oninput={(e) => {
                      webUiDraft = {
                        ...webUiDraft,
                        web_ui_port: Number(e.currentTarget.value) || 8787,
                      };
                      webUiDirty = true;
                    }}
                  />
                </label>
              </div>

              <div class="field-row">
                <label>
                  <span>{t("settings.webui.password_label")}</span>
                  <div class="secret-row">
                    <input
                      type={webUiShowPassword ? "text" : "password"}
                      value={webUiDraft.web_ui_password}
                      oninput={(e) => {
                        webUiDraft = {
                          ...webUiDraft,
                          web_ui_password: e.currentTarget.value,
                        };
                        webUiDirty = true;
                      }}
                    />
                    <button
                      type="button"
                      class="small"
                      onclick={() => (webUiShowPassword = !webUiShowPassword)}
                    >
                      {webUiShowPassword
                        ? t("settings.webui.btn_hide")
                        : t("settings.webui.btn_show")}
                    </button>
                    <button
                      type="button"
                      class="small"
                      disabled={!webUiDraft.web_ui_password}
                      onclick={() => copyToClipboard(webUiDraft.web_ui_password)}
                    >
                      {t("settings.webui.btn_copy")}
                    </button>
                    <button
                      type="button"
                      class="small"
                      disabled={webUiRegenerating}
                      onclick={handleRegenerateWebUiPassword}
                    >
                      {t("settings.webui.btn_regen")}
                    </button>
                  </div>
                </label>
              </div>

              <div class="btn-row">
                <button
                  class="primary"
                  disabled={webUiSaving}
                  onclick={() => saveWebUiConfig(webUiDraft)}
                >
                  {t("settings.webui.btn_save")}
                </button>
              </div>

              <p class="sub cli-hint">
                <code>
                  {t("settings.webui.cli_hint", {
                    port: webUiDraft.web_ui_port,
                    bind: webUiDraft.web_ui_bind || "127.0.0.1",
                  })}
                </code>
              </p>
            </div>
          {/if}
        </div>
      {/if}
    </div>

    <!-- 6. Multi-Channel Discord Webhooks -->
    <div class="card">
      <div class="card-head-row">
        <div>
          <h2>{t("discord.section.title")}</h2>
          <p class="sub">{t("discord.section.desc")}</p>
        </div>
        <button
          class="primary small"
          onclick={() => {
            editingWebhook = null;
            showWebhookModal = true;
          }}
        >
          + {t("discord.btn.add")}
        </button>
      </div>

      {#if snapshot.config.discord_webhooks.length === 0}
        <p class="sub">
          {isWindowsDesktop
            ? t("discord.section.empty")
            : t("discord.section.empty_linux")}
        </p>
      {:else}
        <div class="webhook-list">
          {#each snapshot.config.discord_webhooks as wh (wh.id)}
            {@const revealed = Boolean(revealedWebhookIds[wh.id])}
            {@const feedback = webhookTestResult[wh.id]}
            <div class="webhook-card" class:disabled={!wh.enabled}>
              <div class="wh-top">
                <label class="toggle">
                  <input
                    type="checkbox"
                    checked={wh.enabled}
                    onchange={() => toggleWebhook(wh)}
                  />
                  <strong>{wh.name}</strong>
                </label>

                <span class="wh-url" title={revealed ? wh.webhook_url : ""}>
                  {revealed ? wh.webhook_url : maskWebhookUrl(wh.webhook_url)}
                </span>

                <button
                  class="small"
                  onclick={() =>
                    (revealedWebhookIds = {
                      ...revealedWebhookIds,
                      [wh.id]: !revealed,
                    })}
                >
                  {revealed ? t("discord.btn.hide_url") : t("discord.btn.show_url")}
                </button>

                <div class="wh-actions">
                  <button
                    class="small"
                    disabled={testingWebhookId === wh.id}
                    onclick={() => testWebhookCard(wh)}
                  >
                    {testingWebhookId === wh.id
                      ? t("discord.btn.testing")
                      : t("discord.btn.test")}
                  </button>
                  <button
                    class="small"
                    onclick={() => {
                      editingWebhook = wh;
                      showWebhookModal = true;
                    }}
                  >
                    {t("radar.cat.edit")}
                  </button>
                  <button
                    class="small danger"
                    onclick={() => removeWebhook(wh)}
                  >
                    {t("radar.cat.remove")}
                  </button>
                </div>
              </div>

              <div class="wh-badges">
                <span class="filter-pill">
                  {wh.language === "fr"
                    ? "FR"
                    : wh.language === "app"
                      ? t("discord.lang.app_badge")
                      : "EN"}
                </span>
                {#each wh.events as rule (rule.event_type)}
                  <span class="ev-pill">
                    {t(eventLabelKey(rule.event_type))}
                    {#if rule.mention_target}
                      <span class="ping-dot" title={rule.mention_target}>🔔</span>
                    {/if}
                  </span>
                {/each}
                {#if wh.source_filter !== "all"}
                  <span class="filter-pill">
                    {wh.source_filter === "radar_only"
                      ? t("discord.source.radar")
                      : t("discord.source.main")}
                  </span>
                {/if}
                {#each wh.tag_filters as tg (tg)}
                  <span class="filter-pill">#{tg}</span>
                {/each}
              </div>

              {#if feedback}
                <div
                  class="wh-feedback"
                  class:ok={feedback.ok}
                  class:err={!feedback.ok}
                >
                  {feedback.msg}
                </div>
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    </div>

    <!-- 5. Updates & Version -->
    <div class="card">
      <h2>{t("settings.updates.title")}</h2>
      <div class="version-summary">
        <span class="ver-badge">
          {t("settings.updates.current_version", {
            version: updater?.current_version ?? "—",
          })}
        </span>
        {#if updater}
          <span class="mode-pill">
            {updater.install_mode === "installed"
              ? t("updater.mode.installed")
              : t("updater.mode.portable")}
          </span>
          {#if updater.update_info}
            <span class="avail-pill">
              {t("settings.updates.available", {
                version: updater.update_info.latest_version,
              })}
            </span>
          {:else}
            <span class="sub">{t("settings.updates.up_to_date")}</span>
          {/if}
        {/if}
      </div>
      <div class="btn-row">
        <button
          class="primary"
          disabled={checkingUpdates}
          onclick={handleCheckUpdates}
        >
          {checkingUpdates
            ? t("settings.updates.checking")
            : t("settings.updates.check_btn")}
        </button>
        <button onclick={handleOpenCurrentNotes}>
          {t("settings.updates.notes_btn", {
            version: updater?.current_version ?? "",
          })}
        </button>
      </div>
    </div>

    <!-- 6. JSON Configuration -->
    <div class="card">
      <h2>{t("settings.json.title")}</h2>
      <p class="sub">
        {isLinuxHost ? t("settings.json.desc_linux") : t("settings.json.desc")}
      </p>
      <div class="btn-row">
        <button class="primary" onclick={exportConfig}>{t("settings.json.export")}</button>
        <button onclick={importConfig}>{t("settings.json.import")}</button>
      </div>
    </div>
  </section>
{/if}

{#if showWebhookModal}
  <DiscordWebhookModal
    initial={editingWebhook}
    onClose={() => (showWebhookModal = false)}
    onSaved={() => appStore.refresh()}
  />
{/if}

<style>
  .settings-tab {
    display: flex;
    flex-direction: column;
    gap: 14px;
    height: 100%;
    overflow-y: auto;
    padding-right: 4px;
  }

  .card {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .card h2 {
    font-size: 14px;
    font-weight: 700;
  }

  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }

  .toggle {
    display: flex;
    align-items: center;
    gap: 8px;
    cursor: pointer;
    font-size: 13px;
  }

  .debug-toggle-block {
    margin-top: 2px;
    padding-top: 8px;
    border-top: 1px dashed var(--border);
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .debug-desc {
    padding-left: 22px;
  }

  .toggle-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
    gap: 8px;
  }

  .field-row {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(175px, 1fr));
    gap: 10px;
  }

  .lang-row {
    max-width: 260px;
  }

  .field-row label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-muted);
  }

  .field-row select {
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 6px 8px;
    font: inherit;
  }

  .sim-box {
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .sim-row {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }

  .sim-row input {
    width: 160px;
  }

  .blacklist-block {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 4px;
  }

  .bl-add {
    display: flex;
    gap: 6px;
    max-width: 340px;
  }

  .bl-add input {
    flex: 1;
  }

  .tag-list {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .tag-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 5px;
    padding: 3px 7px;
    font-family: Consolas, monospace;
    font-size: 12px;
  }

  .tag-x {
    background: none;
    border: none;
    padding: 0 2px;
    color: var(--text-muted);
    font-size: 13px;
  }

  .tag-x:hover {
    color: var(--red);
  }

  .btn-row {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }

  .version-summary {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    font-size: 12px;
  }

  .ver-badge {
    font-family: Consolas, monospace;
    font-weight: 700;
    color: var(--text);
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 2px 8px;
  }

  .mode-pill {
    font-size: 11px;
    color: var(--text-muted);
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 1px 8px;
  }

  .avail-pill {
    font-size: 11px;
    font-weight: 600;
    color: #e9d5ff;
    background: rgba(145, 71, 255, 0.22);
    border: 1px solid rgba(145, 71, 255, 0.5);
    border-radius: 999px;
    padding: 1px 8px;
  }

  .card-head-row {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }

  .webhook-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .webhook-card {
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .webhook-card.disabled {
    opacity: 0.6;
  }

  .wh-top {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .wh-url {
    font-family: Consolas, monospace;
    font-size: 11px;
    color: var(--text-muted);
    max-width: 260px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .wh-actions {
    margin-left: auto;
    display: flex;
    gap: 6px;
  }

  .wh-badges {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }

  .ev-pill {
    font-size: 11px;
    background: rgba(145, 71, 255, 0.16);
    border: 1px solid rgba(145, 71, 255, 0.4);
    color: #e9d5ff;
    border-radius: 4px;
    padding: 1px 6px;
    display: inline-flex;
    align-items: center;
    gap: 3px;
  }

  .ping-dot {
    font-size: 10px;
  }

  .filter-pill {
    font-size: 11px;
    background: rgba(59, 130, 246, 0.15);
    border: 1px solid rgba(59, 130, 246, 0.4);
    color: #93c5fd;
    border-radius: 4px;
    padding: 1px 6px;
  }

  .wh-feedback {
    font-size: 11px;
    padding: 4px 8px;
    border-radius: 5px;
  }

  .wh-feedback.ok {
    background: rgba(16, 185, 129, 0.14);
    color: #86efac;
  }

  .wh-feedback.err {
    background: rgba(239, 68, 68, 0.14);
    color: #fca5a5;
  }

  .title-with-pill {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    margin-bottom: 2px;
  }

  .opt-pill {
    font-size: 11px;
    font-weight: 600;
    color: var(--text-muted);
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 1px 8px;
  }

  .opt-pill.active {
    color: #86efac;
    background: rgba(16, 185, 129, 0.14);
    border-color: rgba(16, 185, 129, 0.45);
  }

  .opt-section {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-top: 6px;
    border-top: 1px solid var(--border);
  }

  .opt-subbox {
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .secret-row {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
  }

  .secret-row input {
    flex: 1;
    min-width: 180px;
  }

  .webui-url-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 6px 10px;
  }

  .webui-url {
    font-family: Consolas, monospace;
    font-size: 12px;
    color: #c4b5fd;
  }

  .cli-hint code {
    font-family: Consolas, monospace;
    font-size: 11px;
    color: var(--text-muted);
  }
</style>
