<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api } from "../lib/api";
  import {
    bridgePickTextFile,
    inferTagFromFilename,
    isTauri,
  } from "../lib/bridge";
  import { appStore } from "../lib/store.svelte";
  import { t } from "../i18n/index.svelte";

  interface Props {
    onClose: () => void;
    onImported: () => void;
  }

  let { onClose, onImported }: Props = $props();

  let rawText = $state("");
  let tag = $state("");
  let busy = $state(false);
  let localError = $state<string | null>(null);

  async function pickTxtFile() {
    localError = null;
    try {
      if (isTauri) {
        const path = await open({
          multiple: false,
          filters: [{ name: "Text", extensions: ["txt", "csv", "list"] }],
        });
        if (typeof path === "string") {
          const res = await api.readRadarTextFile(path);
          rawText = res.content;
          if (res.suggested_tag) {
            tag = res.suggested_tag;
          }
        }
      } else {
        const picked = await bridgePickTextFile(".txt,.csv,.list,text/plain");
        if (picked) {
          rawText = picked.content;
          const inferred = inferTagFromFilename(picked.name);
          if (inferred) {
            tag = inferred;
          }
        }
      }
    } catch (e) {
      localError = String(e);
    }
  }

  async function submitImport() {
    if (!rawText.trim()) return;
    busy = true;
    localError = null;
    try {
      const res = await api.importRadarChannels(rawText, tag.trim() || null);
      appStore.notify(
        t("radar.import.result", {
          added: res.added,
          tagged: res.tagged,
          skipped: res.skipped,
          total: res.total_channels,
        }),
      );
      await appStore.refreshRadar();
      onImported();
      onClose();
    } catch (e) {
      localError = String(e);
    } finally {
      busy = false;
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onclick={onClose}>
  <div class="modal" onclick={(e) => e.stopPropagation()}>
    <header class="modal-head">
      <h2>{t("radar.import.title")}</h2>
      <button class="small" onclick={onClose}>✕</button>
    </header>

    <p class="sub">{t("radar.import.desc")}</p>

    <div class="file-row">
      <button type="button" onclick={pickTxtFile}>
        📄 {t("radar.import.pick_file")}
      </button>
    </div>

    <label class="field">
      <span>{t("radar.import.tag_label")}</span>
      <input
        type="text"
        maxlength="32"
        placeholder={t("radar.import.tag_ph")}
        bind:value={tag}
      />
    </label>

    <label class="field">
      <span>{t("radar.import.text_label")}</span>
      <textarea
        rows="9"
        placeholder={t("radar.import.text_ph")}
        bind:value={rawText}
      ></textarea>
    </label>

    {#if localError}
      <div class="err-box">{localError}</div>
    {/if}

    <footer class="modal-foot">
      <button type="button" onclick={onClose}>{t("radar.cat.cancel")}</button>
      <button
        type="button"
        class="primary"
        disabled={busy || !rawText.trim()}
        onclick={submitImport}
      >
        {busy ? t("radar.import.importing") : t("radar.import.submit")}
      </button>
    </footer>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.7);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 60;
    padding: 16px;
  }

  .modal {
    width: 100%;
    max-width: 540px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 16px 18px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .modal-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .modal-head h2 {
    font-size: 15px;
    font-weight: 700;
  }

  .sub {
    font-size: 12px;
    color: var(--text-muted);
    line-height: 1.45;
  }

  .file-row {
    display: flex;
    gap: 8px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 12px;
    color: var(--text-muted);
  }

  textarea {
    width: 100%;
    background: var(--surface-2);
    border: 1px solid var(--border);
    color: var(--text);
    border-radius: 6px;
    padding: 8px 10px;
    font-family: Consolas, monospace;
    font-size: 12px;
    resize: vertical;
  }

  .err-box {
    background: rgba(239, 68, 68, 0.14);
    border: 1px solid rgba(239, 68, 68, 0.4);
    color: #fca5a5;
    border-radius: 6px;
    padding: 8px 10px;
    font-size: 12px;
  }

  .modal-foot {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 4px;
  }
</style>
