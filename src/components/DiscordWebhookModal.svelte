<script lang="ts">
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import {
    cloneTemplate,
    defaultEventTemplate,
    resolveWebhookLang,
  } from "../lib/discordTemplates";
  import { i18n, t } from "../i18n/index.svelte";
  import type {
    DiscordWebhookConfig,
    WebhookEventRule,
    WebhookEventTemplate,
    WebhookEventType,
    WebhookLanguage,
    WebhookSourceFilter,
  } from "../lib/types";
  import type { TranslationKey } from "../i18n/en";
  import DiscordEmbedEditor from "./DiscordEmbedEditor.svelte";

  interface Props {
    initial: DiscordWebhookConfig | null;
    onClose: () => void;
    onSaved: () => void;
  }

  let { initial, onClose, onSaved }: Props = $props();

  type MentionPreset = "none" | "here" | "everyone" | "custom";

  const ALL_EVENTS: { type: WebhookEventType; labelKey: TranslationKey }[] = [
    { type: "giveaway_detected", labelKey: "discord.ev.giveaway_detected" },
    { type: "giveaway_joined", labelKey: "discord.ev.giveaway_joined" },
    { type: "giveaway_won", labelKey: "discord.ev.giveaway_won" },
    { type: "drop_claimed", labelKey: "discord.ev.drop_claimed" },
    { type: "bonus_chest_claimed", labelKey: "discord.ev.bonus_chest_claimed" },
    { type: "watch_streak", labelKey: "discord.ev.watch_streak" },
    { type: "raid_joined", labelKey: "discord.ev.raid_joined" },
    { type: "moment_claimed", labelKey: "discord.ev.moment_claimed" },
    { type: "channel_online", labelKey: "discord.ev.channel_online" },
    { type: "channel_offline", labelKey: "discord.ev.channel_offline" },
    { type: "chat_mention", labelKey: "discord.ev.chat_mention" },
    { type: "system_alert", labelKey: "discord.ev.system_alert" },
  ];

  interface EventRowState {
    enabled: boolean;
    preset: MentionPreset;
    customIds: string;
    template: WebhookEventTemplate | null;
  }

  function buildInitialRows(
    src: DiscordWebhookConfig | null,
  ): Record<WebhookEventType, EventRowState> {
    const map = {} as Record<WebhookEventType, EventRowState>;
    for (const ev of ALL_EVENTS) {
      const rule = src?.events.find((r) => r.event_type === ev.type);
      if (!rule) {
        map[ev.type] = {
          enabled: src === null && ev.type === "giveaway_detected",
          preset: "none",
          customIds: "",
          template: null,
        };
      } else {
        const raw = (rule.mention_target ?? "").trim();
        let preset: MentionPreset = "none";
        let customIds = "";
        if (raw.toLowerCase() === "@here") preset = "here";
        else if (raw.toLowerCase() === "@everyone") preset = "everyone";
        else if (raw.length > 0) {
          preset = "custom";
          customIds = raw;
        }
        map[ev.type] = {
          enabled: true,
          preset,
          customIds,
          template: rule.template ? cloneTemplate(rule.template) : null,
        };
      }
    }
    return map;
  }

  const init = (() => initial)();
  let activeTab = $state<"general" | "editor">("general");
  let name = $state(init?.name ?? "");
  let webhookUrl = $state(init?.webhook_url ?? "");
  let customUsername = $state(init?.custom_username ?? "");
  let language = $state<WebhookLanguage>(init?.language ?? "en");
  let enabled = $state(init?.enabled ?? true);
  let sourceFilter = $state<WebhookSourceFilter>(init?.source_filter ?? "all");
  let tagFiltersText = $state((init?.tag_filters ?? []).join(", "));
  let rows = $state<Record<WebhookEventType, EventRowState>>(
    buildInitialRows(init),
  );

  let selectedEvent = $state<WebhookEventType>(
    init?.events[0]?.event_type ?? "giveaway_detected",
  );

  let saving = $state(false);
  let testing = $state(false);
  let testFeedback = $state<{ ok: boolean; msg: string } | null>(null);
  let localError = $state<string | null>(null);

  const enabledEvents = $derived(
    ALL_EVENTS.filter((ev) => rows[ev.type].enabled),
  );

  const effectiveSelectedEvent = $derived.by<WebhookEventType>(() => {
    if (rows[selectedEvent]?.enabled) return selectedEvent;
    return enabledEvents[0]?.type ?? "giveaway_detected";
  });

  const effectiveLang = $derived(resolveWebhookLang(language, i18n.lang));

  const currentEditorTemplate = $derived.by<WebhookEventTemplate>(() => {
    const row = rows[effectiveSelectedEvent];
    if (row?.template) return row.template;
    return defaultEventTemplate(effectiveSelectedEvent, effectiveLang);
  });

  function mentionTargetFor(evType: WebhookEventType): string | null {
    const r = rows[evType];
    if (!r) return null;
    if (r.preset === "here") return "@here";
    if (r.preset === "everyone") return "@everyone";
    if (r.preset === "custom" && r.customIds.trim()) return r.customIds.trim();
    return null;
  }

  function buildPayload(): DiscordWebhookConfig {
    const events: WebhookEventRule[] = [];
    for (const ev of ALL_EVENTS) {
      const r = rows[ev.type];
      if (!r.enabled) continue;
      events.push({
        event_type: ev.type,
        mention_target: mentionTargetFor(ev.type),
        template: r.template ? cloneTemplate(r.template) : null,
      });
    }

    const tag_filters = tagFiltersText
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);

    return {
      id: initial?.id ?? "",
      name: name.trim(),
      webhook_url: webhookUrl.trim(),
      enabled,
      language,
      custom_username: customUsername.trim() || null,
      events,
      source_filter: sourceFilter,
      tag_filters,
    };
  }

  function openEditorFor(evType: WebhookEventType) {
    selectedEvent = evType;
    activeTab = "editor";
  }

  function handleTemplateChange(next: WebhookEventTemplate) {
    rows[effectiveSelectedEvent].template = next;
  }

  function handleResetDefaultEn() {
    rows[effectiveSelectedEvent].template = defaultEventTemplate(
      effectiveSelectedEvent,
      "en",
    );
  }

  async function handleSave() {
    localError = null;
    saving = true;
    try {
      const payload = buildPayload();
      await api.upsertDiscordWebhook(payload);
      await appStore.refresh();
      appStore.notify(t("discord.toast.saved", { name: payload.name }));
      onSaved();
      onClose();
    } catch (e) {
      localError = String(e);
    } finally {
      saving = false;
    }
  }

  async function handleTest(targetEvent?: WebhookEventType | null) {
    localError = null;
    testFeedback = null;
    testing = true;
    try {
      const payload = buildPayload();
      if (!payload.name) payload.name = "Test";
      const res = await api.testDiscordWebhook(payload, targetEvent ?? null);
      testFeedback = { ok: true, msg: res.message };
    } catch (e) {
      testFeedback = { ok: false, msg: String(e) };
    } finally {
      testing = false;
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onclick={onClose}>
  <div
    class="modal"
    class:wide={activeTab === "editor"}
    onclick={(e) => e.stopPropagation()}
  >
    <header class="modal-head">
      <div class="head-left">
        <h2>
          {initial ? t("discord.modal.edit_title") : t("discord.modal.add_title")}
        </h2>
        <div class="tab-switch">
          <button
            type="button"
            class="tab-btn"
            class:active={activeTab === "general"}
            onclick={() => (activeTab = "general")}
          >
            {t("discord.modal.tab_general")}
          </button>
          <button
            type="button"
            class="tab-btn"
            class:active={activeTab === "editor"}
            disabled={enabledEvents.length === 0}
            onclick={() => (activeTab = "editor")}
          >
            {t("discord.modal.tab_editor")}
          </button>
        </div>
      </div>
      <button class="small" onclick={onClose}>✕</button>
    </header>

    <div class="modal-body">
      {#if activeTab === "general"}
        <div class="top-grid-3">
          <label class="field">
            <span>{t("discord.modal.name")}</span>
            <input
              type="text"
              placeholder={t("discord.modal.name_ph")}
              bind:value={name}
            />
          </label>

          <label class="field">
            <span>{t("discord.modal.bot_name")}</span>
            <input
              type="text"
              placeholder="TwitchViewer"
              bind:value={customUsername}
            />
          </label>

          <label class="field">
            <span>{t("discord.modal.language")}</span>
            <select bind:value={language}>
              <option value="en">{t("discord.lang.en")}</option>
              <option value="fr">{t("discord.lang.fr")}</option>
              <option value="app">{t("discord.lang.app")}</option>
            </select>
          </label>
        </div>

        <label class="field">
          <span>{t("discord.modal.url")}</span>
          <input
            type="password"
            placeholder="https://discord.com/api/webhooks/..."
            bind:value={webhookUrl}
          />
        </label>

        <div class="section-head">
          <span>{t("discord.modal.events_title")}</span>
          <span class="hint" title={t("discord.modal.role_id_help")}>
            ⓘ {t("discord.modal.role_id_short")}
          </span>
        </div>

        <div class="events-grid">
          {#each ALL_EVENTS as ev (ev.type)}
            {@const row = rows[ev.type]}
            <div class="ev-row" class:checked={row.enabled}>
              <label class="ev-check">
                <input type="checkbox" bind:checked={row.enabled} />
                <span>{t(ev.labelKey)}</span>
              </label>

              {#if row.enabled}
                <div class="ping-controls">
                  <select bind:value={row.preset}>
                    <option value="none">{t("discord.ping.none")}</option>
                    <option value="here">@here</option>
                    <option value="everyone">@everyone</option>
                    <option value="custom">{t("discord.ping.role_ids")}</option>
                  </select>
                  {#if row.preset === "custom"}
                    <input
                      type="text"
                      class="role-input"
                      placeholder={t("discord.ping.role_ids_ph")}
                      title={t("discord.modal.role_id_help")}
                      bind:value={row.customIds}
                    />
                  {/if}
                  <button
                    type="button"
                    class="small edit-tpl-btn"
                    class:customized={row.template !== null}
                    title={t("discord.editor.open_event_tip")}
                    onclick={() => openEditorFor(ev.type)}
                  >
                    {row.template
                      ? t("discord.editor.btn_custom")
                      : t("discord.editor.btn_customize")}
                  </button>
                </div>
              {/if}
            </div>
          {/each}
        </div>

        <div class="filters-grid">
          <label class="field">
            <span>{t("discord.modal.source_filter")}</span>
            <select bind:value={sourceFilter}>
              <option value="all">{t("discord.source.all")}</option>
              <option value="main_channels_only">{t("discord.source.main")}</option>
              <option value="radar_only">{t("discord.source.radar")}</option>
            </select>
          </label>

          <label class="field">
            <span>{t("discord.modal.tag_filters")}</span>
            <input
              type="text"
              placeholder={t("discord.modal.tag_filters_ph")}
              bind:value={tagFiltersText}
            />
          </label>
        </div>
      {:else if enabledEvents.length === 0}
        <div class="feedback err">{t("discord.editor.no_events")}</div>
      {:else}
        <DiscordEmbedEditor
          {enabledEvents}
          selectedEvent={effectiveSelectedEvent}
          onSelectEvent={(ev) => (selectedEvent = ev)}
          {language}
          onLanguageChange={(l) => (language = l)}
          {customUsername}
          mentionTarget={mentionTargetFor(effectiveSelectedEvent)}
          template={currentEditorTemplate}
          onChange={handleTemplateChange}
          onResetDefaultEn={handleResetDefaultEn}
          onTestEvent={(ev) => handleTest(ev)}
          {testing}
          canTest={Boolean(webhookUrl.trim())}
        />
      {/if}

      {#if testFeedback}
        <div class="feedback" class:ok={testFeedback.ok} class:err={!testFeedback.ok}>
          {testFeedback.msg}
        </div>
      {/if}

      {#if localError}
        <div class="feedback err">{localError}</div>
      {/if}
    </div>

    <footer class="modal-foot">
      <button
        type="button"
        disabled={testing || !webhookUrl.trim()}
        onclick={() =>
          handleTest(activeTab === "editor" ? effectiveSelectedEvent : null)}
      >
        {testing ? t("discord.btn.testing") : t("discord.btn.test")}
      </button>
      <div class="foot-right">
        <button type="button" onclick={onClose}>
          {t("radar.cat.cancel")}
        </button>
        <button
          type="button"
          class="primary"
          disabled={saving || !name.trim() || !webhookUrl.trim()}
          onclick={handleSave}
        >
          {t("discord.modal.save")}
        </button>
      </div>
    </footer>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.72);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 80;
    padding: 16px;
  }

  .modal {
    width: 100%;
    max-width: 720px;
    max-height: 88vh;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 16px 18px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    transition: max-width 0.15s ease;
  }

  .modal.wide {
    max-width: 1060px;
  }

  .modal-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }

  .head-left {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }

  .modal-head h2 {
    font-size: 15px;
    font-weight: 700;
  }

  .tab-switch {
    display: inline-flex;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 2px;
    gap: 2px;
  }

  .tab-btn {
    font-size: 11px;
    padding: 4px 10px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-muted);
  }

  .tab-btn.active {
    background: rgba(145, 70, 255, 0.24);
    color: #fff;
    font-weight: 600;
  }

  .modal-body {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-right: 4px;
  }

  .top-grid-3 {
    display: grid;
    grid-template-columns: 1.1fr 1fr 0.9fr;
    gap: 10px;
  }

  @media (max-width: 640px) {
    .top-grid-3,
    .filters-grid {
      grid-template-columns: 1fr;
    }
  }

  .filters-grid {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-muted);
  }

  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 12px;
    font-weight: 600;
    color: var(--text);
    margin-top: 2px;
  }

  .hint {
    font-size: 11px;
    font-weight: 400;
    color: var(--text-muted);
    cursor: help;
  }

  .events-grid {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .ev-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 6px 10px;
    flex-wrap: wrap;
  }

  .ev-row.checked {
    border-color: rgba(145, 71, 255, 0.5);
    background: rgba(145, 71, 255, 0.08);
  }

  .ev-check {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 12px;
    cursor: pointer;
    min-width: 185px;
  }

  .ping-controls {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 1;
    justify-content: flex-end;
    flex-wrap: wrap;
  }

  .ping-controls select {
    font-size: 12px;
    padding: 3px 6px;
  }

  .role-input {
    width: 155px;
    font-size: 12px;
    padding: 3px 7px;
    font-family: Consolas, monospace;
  }

  .edit-tpl-btn.customized {
    border-color: rgba(145, 70, 255, 0.6);
    background: rgba(145, 70, 255, 0.16);
    color: #e9d5ff;
  }

  .feedback {
    border-radius: 6px;
    padding: 8px 10px;
    font-size: 12px;
  }

  .feedback.ok {
    background: rgba(16, 185, 129, 0.14);
    border: 1px solid rgba(16, 185, 129, 0.45);
    color: #86efac;
  }

  .feedback.err {
    background: rgba(239, 68, 68, 0.14);
    border: 1px solid rgba(239, 68, 68, 0.45);
    color: #fca5a5;
  }

  .modal-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding-top: 4px;
    border-top: 1px solid var(--border);
  }

  .foot-right {
    display: flex;
    gap: 8px;
  }
</style>
