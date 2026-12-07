<script lang="ts">
  import { i18n, t } from "../i18n/index.svelte";
  import type { TranslationKey } from "../i18n/en";
  import {
    buildPreviewVariables,
    cloneTemplate,
    COMMON_VARIABLES,
    defaultEventTemplate,
    formatMentionPreview,
    getEventSpecificVariables,
    renderPreviewText,
    resolveWebhookLang,
    SAMPLE_AVATAR_URL,
  } from "../lib/discordTemplates";
  import type {
    WebhookEventTemplate,
    WebhookEventType,
    WebhookLanguage,
  } from "../lib/types";

  interface Props {
    enabledEvents: { type: WebhookEventType; labelKey: TranslationKey }[];
    selectedEvent: WebhookEventType;
    onSelectEvent: (ev: WebhookEventType) => void;
    language: WebhookLanguage;
    onLanguageChange: (lang: WebhookLanguage) => void;
    customUsername: string;
    mentionTarget: string | null;
    template: WebhookEventTemplate;
    onChange: (next: WebhookEventTemplate) => void;
    onResetDefaultEn: () => void;
    onTestEvent: (ev: WebhookEventType) => void;
    testing: boolean;
    canTest: boolean;
  }

  let {
    enabledEvents,
    selectedEvent,
    onSelectEvent,
    language,
    onLanguageChange,
    customUsername,
    mentionTarget,
    template,
    onChange,
    onResetDefaultEn,
    onTestEvent,
    testing,
    canTest,
  }: Props = $props();

  type FocusTarget =
    | { kind: "content" }
    | { kind: "title" }
    | { kind: "description" }
    | { kind: "footer" }
    | { kind: "field_name"; idx: number }
    | { kind: "field_value"; idx: number };

  let lastFocus = $state<FocusTarget>({ kind: "content" });
  let lastElement = $state<HTMLInputElement | HTMLTextAreaElement | null>(null);

  const effectiveLang = $derived(resolveWebhookLang(language, i18n.lang));
  const specificVars = $derived(getEventSpecificVariables(selectedEvent));
  const mentionPreview = $derived(formatMentionPreview(mentionTarget));
  const previewVars = $derived(
    buildPreviewVariables(selectedEvent, mentionPreview, effectiveLang),
  );

  const previewContent = $derived.by(() => {
    const rendered = renderPreviewText(template.content_template, previewVars);
    if (!rendered && mentionPreview) return mentionPreview;
    return rendered;
  });

  const previewTitle = $derived(
    renderPreviewText(template.embed_title, previewVars),
  );
  const previewDesc = $derived(
    renderPreviewText(template.embed_description, previewVars),
  );
  const previewFooter = $derived(
    renderPreviewText(template.embed_footer, previewVars),
  );
  const previewFields = $derived(
    template.embed_fields
      .map((fld) => ({
        name: renderPreviewText(fld.name, previewVars),
        value: renderPreviewText(fld.value, previewVars),
        inline: fld.inline,
      }))
      .filter((fld) => fld.name.length > 0 && fld.value.replaceAll("`", "").trim().length > 0),
  );

  const previewColor = $derived(
    /^#[0-9a-fA-F]{6}$/.test(template.embed_color.trim())
      ? template.embed_color.trim()
      : "#9146FF",
  );

  const botDisplayName = $derived(customUsername.trim() || "TwitchViewer");
  const nowTimeLabel = $derived(
    new Date().toLocaleTimeString(i18n.localeTag, {
      hour: "2-digit",
      minute: "2-digit",
    }),
  );

  function update(patch: Partial<WebhookEventTemplate>) {
    onChange({
      ...cloneTemplate(template),
      ...patch,
    });
  }

  function updateField(
    idx: number,
    patch: Partial<{ name: string; value: string; inline: boolean }>,
  ) {
    const next = cloneTemplate(template);
    if (!next.embed_fields[idx]) return;
    next.embed_fields[idx] = { ...next.embed_fields[idx], ...patch };
    onChange(next);
  }

  function addField() {
    if (template.embed_fields.length >= 25) return;
    const next = cloneTemplate(template);
    next.embed_fields.push({ name: "Field", value: "{channel}", inline: true });
    onChange(next);
  }

  function removeField(idx: number) {
    const next = cloneTemplate(template);
    next.embed_fields.splice(idx, 1);
    onChange(next);
  }

  function moveField(idx: number, delta: -1 | 1) {
    const target = idx + delta;
    if (target < 0 || target >= template.embed_fields.length) return;
    const next = cloneTemplate(template);
    const [moved] = next.embed_fields.splice(idx, 1);
    next.embed_fields.splice(target, 0, moved);
    onChange(next);
  }

  function trackFocus(
    target: FocusTarget,
    el: HTMLInputElement | HTMLTextAreaElement,
  ) {
    lastFocus = target;
    lastElement = el;
  }

  function insertVariable(token: string) {
    const spliceAtCaret = (cur: string): string => {
      if (lastElement && typeof lastElement.selectionStart === "number") {
        const start = lastElement.selectionStart;
        const end = lastElement.selectionEnd ?? start;
        return cur.slice(0, start) + token + cur.slice(end);
      }
      return cur.length > 0 && !cur.endsWith(" ") ? `${cur} ${token}` : `${cur}${token}`;
    };

    switch (lastFocus.kind) {
      case "content":
        update({ content_template: spliceAtCaret(template.content_template) });
        break;
      case "title":
        update({ embed_title: spliceAtCaret(template.embed_title) });
        break;
      case "description":
        update({ embed_description: spliceAtCaret(template.embed_description) });
        break;
      case "footer":
        update({ embed_footer: spliceAtCaret(template.embed_footer) });
        break;
      case "field_name": {
        const cur = template.embed_fields[lastFocus.idx]?.name ?? "";
        updateField(lastFocus.idx, { name: spliceAtCaret(cur) });
        break;
      }
      case "field_value": {
        const cur = template.embed_fields[lastFocus.idx]?.value ?? "";
        updateField(lastFocus.idx, { value: spliceAtCaret(cur) });
        break;
      }
    }
  }

  interface InlineSeg {
    kind: "text" | "bold" | "code" | "mention";
    text: string;
  }

  function parseInlineSegments(line: string): InlineSeg[] {
    const segs: InlineSeg[] = [];
    const regex = /(\*\*[^*]+\*\*|`[^`]+`|@(?:here|everyone|Role|User))/g;
    let lastIdx = 0;
    for (const match of line.matchAll(regex)) {
      const mIdx = match.index ?? 0;
      if (mIdx > lastIdx) {
        segs.push({ kind: "text", text: line.slice(lastIdx, mIdx) });
      }
      const token = match[0];
      if (token.startsWith("**") && token.endsWith("**")) {
        segs.push({ kind: "bold", text: token.slice(2, -2) });
      } else if (token.startsWith("`") && token.endsWith("`")) {
        segs.push({ kind: "code", text: token.slice(1, -1) });
      } else {
        segs.push({ kind: "mention", text: token });
      }
      lastIdx = mIdx + token.length;
    }
    if (lastIdx < line.length) {
      segs.push({ kind: "text", text: line.slice(lastIdx) });
    }
    return segs;
  }

  function applyPresetLang() {
    onChange(defaultEventTemplate(selectedEvent, effectiveLang));
  }
</script>

<div class="editor-root">
  <!-- Top Controls: Event Selector, Webhook Language & Reset -->
  <div class="editor-toolbar">
    <label class="inline-field">
      <span>{t("discord.editor.event_label")}</span>
      <select
        value={selectedEvent}
        onchange={(e) => onSelectEvent(e.currentTarget.value as WebhookEventType)}
      >
        {#each enabledEvents as ev (ev.type)}
          <option value={ev.type}>{t(ev.labelKey)}</option>
        {/each}
      </select>
    </label>

    <label class="inline-field">
      <span>{t("discord.modal.language")}</span>
      <select
        value={language}
        onchange={(e) => onLanguageChange(e.currentTarget.value as WebhookLanguage)}
      >
        <option value="en">{t("discord.lang.en")}</option>
        <option value="fr">{t("discord.lang.fr")}</option>
        <option value="app">{t("discord.lang.app")}</option>
      </select>
    </label>

    <div class="toolbar-actions">
      <button
        type="button"
        class="small"
        title={t("discord.editor.apply_lang_tip")}
        onclick={applyPresetLang}
      >
        {t("discord.editor.apply_lang")}
      </button>
      <button
        type="button"
        class="small"
        title={t("discord.editor.reset_en_tip")}
        onclick={onResetDefaultEn}
      >
        ↺ {t("discord.editor.reset_en")}
      </button>
    </div>
  </div>

  <!-- Clickable Variables Bar -->
  <div class="vars-bar">
    <span class="vars-label">{t("discord.editor.vars_hint")}</span>
    <div class="vars-pills">
      {#each specificVars as token (token)}
        <button
          type="button"
          class="var-pill specific"
          onclick={() => insertVariable(token)}
        >
          {token}
        </button>
      {/each}
      {#each COMMON_VARIABLES as token (token)}
        <button
          type="button"
          class="var-pill"
          onclick={() => insertVariable(token)}
        >
          {token}
        </button>
      {/each}
    </div>
  </div>

  <!-- Two-Column Workspace: Editor Form + Live Discord Preview -->
  <div class="workspace">
    <div class="form-pane">
      <label class="field">
        <span>{t("discord.editor.content_label")}</span>
        <textarea
          rows="2"
          placeholder={t("discord.editor.content_ph")}
          value={template.content_template}
          onfocus={(e) => trackFocus({ kind: "content" }, e.currentTarget)}
          oninput={(e) => update({ content_template: e.currentTarget.value })}
        ></textarea>
      </label>

      <label class="switch-row">
        <input
          type="checkbox"
          checked={template.use_embed}
          onchange={(e) => update({ use_embed: e.currentTarget.checked })}
        />
        <strong>{t("discord.editor.use_embed")}</strong>
      </label>

      {#if template.use_embed}
        <div class="embed-form">
          <div class="two-col">
            <label class="field">
              <span>{t("discord.editor.embed_title")}</span>
              <input
                type="text"
                value={template.embed_title}
                onfocus={(e) => trackFocus({ kind: "title" }, e.currentTarget)}
                oninput={(e) => update({ embed_title: e.currentTarget.value })}
              />
            </label>

            <label class="field">
              <span>{t("discord.editor.embed_color")}</span>
              <div class="color-row">
                <input
                  type="color"
                  class="color-swatch"
                  value={previewColor}
                  oninput={(e) =>
                    update({ embed_color: e.currentTarget.value.toUpperCase() })}
                />
                <input
                  type="text"
                  class="color-hex"
                  maxlength="7"
                  value={template.embed_color}
                  oninput={(e) => update({ embed_color: e.currentTarget.value })}
                />
              </div>
            </label>
          </div>

          <label class="field">
            <span>{t("discord.editor.embed_desc")}</span>
            <textarea
              rows="2"
              value={template.embed_description}
              onfocus={(e) => trackFocus({ kind: "description" }, e.currentTarget)}
              oninput={(e) => update({ embed_description: e.currentTarget.value })}
            ></textarea>
          </label>

          <label class="field">
            <span>{t("discord.editor.embed_footer")}</span>
            <input
              type="text"
              value={template.embed_footer}
              onfocus={(e) => trackFocus({ kind: "footer" }, e.currentTarget)}
              oninput={(e) => update({ embed_footer: e.currentTarget.value })}
            />
          </label>

          <div class="toggles-row">
            <label class="mini-toggle">
              <input
                type="checkbox"
                checked={template.embed_url_enabled}
                onchange={(e) =>
                  update({ embed_url_enabled: e.currentTarget.checked })}
              />
              <span>{t("discord.editor.embed_url")}</span>
            </label>
            <label class="mini-toggle">
              <input
                type="checkbox"
                checked={template.embed_show_author}
                onchange={(e) =>
                  update({ embed_show_author: e.currentTarget.checked })}
              />
              <span>{t("discord.editor.embed_author")}</span>
            </label>
            <label class="mini-toggle">
              <input
                type="checkbox"
                checked={template.embed_show_thumbnail}
                onchange={(e) =>
                  update({ embed_show_thumbnail: e.currentTarget.checked })}
              />
              <span>{t("discord.editor.embed_thumb")}</span>
            </label>
            <label class="mini-toggle">
              <input
                type="checkbox"
                checked={template.embed_timestamp}
                onchange={(e) =>
                  update({ embed_timestamp: e.currentTarget.checked })}
              />
              <span>{t("discord.editor.embed_timestamp")}</span>
            </label>
          </div>

          <!-- Fields Manager -->
          <div class="fields-box">
            <div class="fields-head">
              <span>
                {t("discord.editor.fields_title", {
                  count: template.embed_fields.length,
                })}
              </span>
              <button
                type="button"
                class="small"
                disabled={template.embed_fields.length >= 25}
                onclick={addField}
              >
                + {t("discord.editor.field_add")}
              </button>
            </div>

            {#if template.embed_fields.length === 0}
              <div class="fields-empty">{t("discord.editor.fields_empty")}</div>
            {:else}
              <div class="fields-list">
                {#each template.embed_fields as fld, idx (idx)}
                  <div class="field-item">
                    <input
                      type="text"
                      class="fld-name"
                      placeholder={t("discord.editor.field_name_ph")}
                      value={fld.name}
                      onfocus={(e) =>
                        trackFocus({ kind: "field_name", idx }, e.currentTarget)}
                      oninput={(e) =>
                        updateField(idx, { name: e.currentTarget.value })}
                    />
                    <input
                      type="text"
                      class="fld-val"
                      placeholder={t("discord.editor.field_value_ph")}
                      value={fld.value}
                      onfocus={(e) =>
                        trackFocus({ kind: "field_value", idx }, e.currentTarget)}
                      oninput={(e) =>
                        updateField(idx, { value: e.currentTarget.value })}
                    />
                    <label class="fld-inline" title="Inline">
                      <input
                        type="checkbox"
                        checked={fld.inline}
                        onchange={(e) =>
                          updateField(idx, { inline: e.currentTarget.checked })}
                      />
                      <span>{t("discord.editor.field_inline")}</span>
                    </label>
                    <button
                      type="button"
                      class="tiny"
                      disabled={idx === 0}
                      onclick={() => moveField(idx, -1)}>▲</button
                    >
                    <button
                      type="button"
                      class="tiny"
                      disabled={idx === template.embed_fields.length - 1}
                      onclick={() => moveField(idx, 1)}>▼</button
                    >
                    <button
                      type="button"
                      class="tiny danger"
                      onclick={() => removeField(idx)}>✕</button
                    >
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        </div>
      {/if}
    </div>

    <!-- Live Discord Preview Pane -->
    <div class="preview-pane">
      <div class="preview-header">
        <span>{t("discord.editor.preview_title")}</span>
        <button
          type="button"
          class="primary small"
          disabled={testing || !canTest}
          onclick={() => onTestEvent(selectedEvent)}
        >
          {testing ? t("discord.btn.testing") : t("discord.editor.send_test")}
        </button>
      </div>

      <div class="discord-canvas">
        <div class="dc-msg">
          <div class="dc-avatar">TV</div>
          <div class="dc-body">
            <div class="dc-author-line">
              <span class="dc-username">{botDisplayName}</span>
              <span class="dc-app-tag">APP</span>
              <span class="dc-time">
                {t("discord.editor.preview_today", { time: nowTimeLabel })}
              </span>
            </div>

            {#if previewContent}
              <div class="dc-content">
                {#each previewContent.split("\n") as line, lIdx (lIdx)}
                  <div class="dc-line">
                    {#each parseInlineSegments(line) as seg, sIdx (sIdx)}
                      {#if seg.kind === "bold"}
                        <strong>{seg.text}</strong>
                      {:else if seg.kind === "code"}
                        <code class="dc-code">{seg.text}</code>
                      {:else if seg.kind === "mention"}
                        <span class="dc-mention">{seg.text}</span>
                      {:else}
                        {seg.text}
                      {/if}
                    {/each}
                  </div>
                {/each}
              </div>
            {/if}

            {#if template.use_embed}
              <div class="dc-embed" style:border-left-color={previewColor}>
                <div class="dc-embed-main">
                  {#if template.embed_show_author}
                    <div class="dc-embed-author">
                      <img src={SAMPLE_AVATAR_URL} alt="avatar" />
                      <span>twitch_streamer</span>
                    </div>
                  {/if}

                  {#if previewTitle}
                    <div
                      class="dc-embed-title"
                      class:clickable={template.embed_url_enabled}
                    >
                      {previewTitle}
                    </div>
                  {/if}

                  {#if previewDesc}
                    <div class="dc-embed-desc">{previewDesc}</div>
                  {/if}

                  {#if previewFields.length > 0}
                    <div class="dc-fields-grid">
                      {#each previewFields as fld, idx (idx)}
                        <div class="dc-field" class:full={!fld.inline}>
                          <div class="dc-field-name">{fld.name}</div>
                          <div class="dc-field-val">
                            {#each parseInlineSegments(fld.value) as seg, sIdx (sIdx)}
                              {#if seg.kind === "bold"}
                                <strong>{seg.text}</strong>
                              {:else if seg.kind === "code"}
                                <code class="dc-code">{seg.text}</code>
                              {:else if seg.kind === "mention"}
                                <span class="dc-mention">{seg.text}</span>
                              {:else}
                                {seg.text}
                              {/if}
                            {/each}
                          </div>
                        </div>
                      {/each}
                    </div>
                  {/if}

                  {#if previewFooter || template.embed_timestamp}
                    <div class="dc-embed-footer">
                      {#if previewFooter}
                        <span>{previewFooter}</span>
                      {/if}
                      {#if previewFooter && template.embed_timestamp}
                        <span>•</span>
                      {/if}
                      {#if template.embed_timestamp}
                        <span>{t("discord.editor.preview_today", { time: nowTimeLabel })}</span>
                      {/if}
                    </div>
                  {/if}
                </div>

                {#if template.embed_show_thumbnail}
                  <img
                    class="dc-embed-thumb"
                    src={SAMPLE_AVATAR_URL}
                    alt="thumbnail"
                  />
                {/if}
              </div>
            {/if}
          </div>
        </div>
      </div>
    </div>
  </div>
</div>

<style>
  .editor-root {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .editor-toolbar {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 7px;
    padding: 8px 10px;
  }

  .inline-field {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 11px;
    color: var(--text-muted);
  }

  .inline-field select {
    font-size: 12px;
    padding: 4px 8px;
  }

  .toolbar-actions {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }

  .vars-bar {
    display: flex;
    flex-direction: column;
    gap: 5px;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 7px 9px;
  }

  .vars-label {
    font-size: 11px;
    color: var(--text-muted);
  }

  .vars-pills {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }

  .var-pill {
    font-family: Consolas, monospace;
    font-size: 11px;
    padding: 2px 6px;
    border-radius: 4px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    color: #c4b5fd;
  }

  .var-pill.specific {
    border-color: rgba(145, 70, 255, 0.55);
    background: rgba(145, 70, 255, 0.14);
    color: #e9d5ff;
  }

  .var-pill:hover {
    border-color: var(--accent);
    color: #fff;
  }

  .workspace {
    display: grid;
    grid-template-columns: minmax(0, 1.15fr) minmax(0, 1fr);
    gap: 12px;
    align-items: start;
  }

  @media (max-width: 900px) {
    .workspace {
      grid-template-columns: 1fr;
    }
  }

  .form-pane {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 3px;
    font-size: 11px;
    color: var(--text-muted);
  }

  .field textarea {
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 6px 8px;
    font-family: inherit;
    font-size: 12px;
    resize: vertical;
  }

  .switch-row {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 12px;
    cursor: pointer;
  }

  .embed-form {
    display: flex;
    flex-direction: column;
    gap: 8px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 7px;
    padding: 9px 10px;
  }

  .two-col {
    display: grid;
    grid-template-columns: 1fr 145px;
    gap: 8px;
  }

  .color-row {
    display: flex;
    align-items: center;
    gap: 5px;
  }

  .color-swatch {
    width: 30px;
    height: 28px;
    padding: 1px;
    cursor: pointer;
  }

  .color-hex {
    flex: 1;
    min-width: 0;
    font-family: Consolas, monospace;
    font-size: 12px;
  }

  .toggles-row {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
  }

  .mini-toggle {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11px;
    color: var(--text);
    cursor: pointer;
  }

  .fields-box {
    display: flex;
    flex-direction: column;
    gap: 6px;
    border-top: 1px solid var(--border);
    padding-top: 7px;
  }

  .fields-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 11px;
    font-weight: 600;
  }

  .fields-empty {
    font-size: 11px;
    color: var(--text-muted);
  }

  .fields-list {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .field-item {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .fld-name {
    width: 34%;
    font-size: 11px;
    padding: 4px 6px;
  }

  .fld-val {
    flex: 1;
    min-width: 0;
    font-size: 11px;
    padding: 4px 6px;
  }

  .fld-inline {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: 10px;
    color: var(--text-muted);
    white-space: nowrap;
  }

  .tiny {
    padding: 2px 5px;
    font-size: 10px;
    border-radius: 4px;
  }

  .tiny.danger:hover {
    border-color: var(--red);
    color: #fca5a5;
  }

  /* Faithful Discord Dark Mockup */
  .preview-pane {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .preview-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    font-weight: 600;
  }

  .discord-canvas {
    background: #313338;
    border: 1px solid #1e1f22;
    border-radius: 8px;
    padding: 12px 14px;
    color: #dbdee1;
    font-family: "Segoe UI", system-ui, sans-serif;
    font-size: 13px;
    line-height: 1.38;
  }

  .dc-msg {
    display: flex;
    align-items: flex-start;
    gap: 11px;
  }

  .dc-avatar {
    width: 36px;
    height: 36px;
    border-radius: 50%;
    background: linear-gradient(135deg, #9146ff, #5865f2);
    color: #fff;
    font-weight: 800;
    font-size: 13px;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  .dc-body {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .dc-author-line {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .dc-username {
    font-weight: 600;
    color: #f2f3f5;
    font-size: 14px;
  }

  .dc-app-tag {
    background: #5865f2;
    color: #fff;
    font-size: 9px;
    font-weight: 700;
    padding: 1px 4px;
    border-radius: 3px;
    letter-spacing: 0.3px;
  }

  .dc-time {
    font-size: 11px;
    color: #949ba4;
  }

  .dc-content {
    display: flex;
    flex-direction: column;
    gap: 2px;
    word-break: break-word;
  }

  .dc-code {
    background: #1e1f22;
    border-radius: 3px;
    padding: 0 4px;
    font-family: Consolas, monospace;
    font-size: 12px;
    color: #e2e8f0;
  }

  .dc-mention {
    background: rgba(88, 101, 242, 0.32);
    color: #c9cdfb;
    border-radius: 3px;
    padding: 0 3px;
    font-weight: 500;
  }

  .dc-embed {
    margin-top: 3px;
    background: #2b2d31;
    border-left: 4px solid #9146ff;
    border-radius: 4px;
    padding: 10px 12px;
    display: flex;
    gap: 12px;
    justify-content: space-between;
  }

  .dc-embed-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .dc-embed-author {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    font-weight: 600;
    color: #f2f3f5;
  }

  .dc-embed-author img {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    object-fit: cover;
  }

  .dc-embed-title {
    font-weight: 700;
    font-size: 14px;
    color: #f2f3f5;
    word-break: break-word;
  }

  .dc-embed-title.clickable {
    color: #00a8fc;
  }

  .dc-embed-desc {
    font-size: 12.5px;
    color: #dbdee1;
    white-space: pre-wrap;
    word-break: break-word;
  }

  .dc-fields-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px 10px;
    margin-top: 2px;
  }

  .dc-field.full {
    grid-column: 1 / -1;
  }

  .dc-field-name {
    font-size: 12px;
    font-weight: 700;
    color: #f2f3f5;
    margin-bottom: 1px;
  }

  .dc-field-val {
    font-size: 12px;
    color: #dbdee1;
    word-break: break-word;
  }

  .dc-embed-thumb {
    width: 56px;
    height: 56px;
    border-radius: 6px;
    object-fit: cover;
    flex-shrink: 0;
  }

  .dc-embed-footer {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 11px;
    color: #949ba4;
    margin-top: 2px;
  }
</style>
