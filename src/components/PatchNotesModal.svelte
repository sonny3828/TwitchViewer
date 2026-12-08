<script lang="ts">
  import { bridgeOpenUrl as openUrl } from "../lib/bridge";
  import { appStore } from "../lib/store.svelte";
  import { parseSimpleMarkdown } from "../lib/markdown";
  import { i18n, t } from "../i18n/index.svelte";
  import type { PatchNotesPayload } from "../lib/types";

  interface Props {
    payload: PatchNotesPayload;
    isPostUpdate: boolean;
    onClose: () => void;
  }

  let { payload, isPostUpdate, onClose }: Props = $props();

  const localizedMarkdown = $derived(
    i18n.lang === "fr"
      ? payload.notes_fr || payload.notes_en
      : payload.notes_en || payload.notes_fr,
  );

  const blocks = $derived(parseSimpleMarkdown(localizedMarkdown));

  async function openOnGithub() {
    if (!payload.release_url) return;
    try {
      await openUrl(payload.release_url);
    } catch (e) {
      appStore.setError(e);
    }
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events -->
<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="backdrop" onclick={onClose}>
  <div class="notes-modal" onclick={(e) => e.stopPropagation()}>
    <header class="head">
      <div class="head-left">
        <span class="ver-pill">v{payload.version}</span>
        <h2>
          {isPostUpdate
            ? t("updater.whats_new.title", { version: payload.version })
            : t("updater.notes.title", { version: payload.version })}
        </h2>
      </div>
      <button class="small" onclick={onClose}>✕</button>
    </header>

    {#if isPostUpdate}
      <p class="sub">{t("updater.whats_new.subtitle")}</p>
    {/if}

    <div class="notes-body">
      {#each blocks as block, idx (idx)}
        {#if block.kind === "h2"}
          <h3>
            {#each block.segments as seg}
              {#if seg.kind === "bold"}<strong>{seg.text}</strong>
              {:else if seg.kind === "code"}<code>{seg.text}</code>
              {:else}{seg.text}{/if}
            {/each}
          </h3>
        {:else if block.kind === "h3"}
          <h4>
            {#each block.segments as seg}
              {#if seg.kind === "bold"}<strong>{seg.text}</strong>
              {:else if seg.kind === "code"}<code>{seg.text}</code>
              {:else}{seg.text}{/if}
            {/each}
          </h4>
        {:else if block.kind === "li"}
          <div class="bullet">
            <span class="dot">•</span>
            <span class="bullet-text">
              {#each block.segments as seg}
                {#if seg.kind === "bold"}<strong>{seg.text}</strong>
                {:else if seg.kind === "code"}<code>{seg.text}</code>
                {:else}{seg.text}{/if}
              {/each}
            </span>
          </div>
        {:else}
          <p class="para">
            {#each block.segments as seg}
              {#if seg.kind === "bold"}<strong>{seg.text}</strong>
              {:else if seg.kind === "code"}<code>{seg.text}</code>
              {:else}{seg.text}{/if}
            {/each}
          </p>
        {/if}
      {/each}
    </div>

    <footer class="foot">
      {#if payload.release_url}
        <button class="small" onclick={openOnGithub}>
          {t("updater.notes.github_btn")} ↗
        </button>
      {:else}
        <span></span>
      {/if}
      <button class="primary" onclick={onClose}>
        {t("updater.whats_new.got_it")}
      </button>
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
    z-index: 90;
    padding: 18px;
  }

  .notes-modal {
    width: 100%;
    max-width: 620px;
    max-height: 82vh;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 18px 20px;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }

  .head-left {
    display: flex;
    align-items: center;
    gap: 9px;
  }

  .ver-pill {
    background: rgba(145, 71, 255, 0.22);
    border: 1px solid rgba(145, 71, 255, 0.55);
    color: #e9d5ff;
    font-weight: 700;
    font-size: 12px;
    padding: 2px 9px;
    border-radius: 999px;
    font-family: Consolas, monospace;
  }

  .head h2 {
    font-size: 15px;
    font-weight: 700;
  }

  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }

  .notes-body {
    flex: 1;
    min-height: 120px;
    overflow-y: auto;
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 7px;
    font-size: 13px;
    line-height: 1.5;
  }

  .notes-body h3 {
    font-size: 14px;
    font-weight: 700;
    color: var(--text);
    margin-top: 6px;
  }

  .notes-body h4 {
    font-size: 12px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: #c4b5fd;
    margin-top: 6px;
  }

  .notes-body h4:first-child {
    margin-top: 0;
  }

  .bullet {
    display: flex;
    align-items: flex-start;
    gap: 8px;
    color: var(--text);
  }

  .dot {
    color: var(--accent);
    font-weight: 700;
    line-height: 1.45;
  }

  .bullet-text {
    flex: 1;
  }

  .para {
    color: var(--text-muted);
  }

  code {
    background: rgba(255, 255, 255, 0.08);
    padding: 1px 5px;
    border-radius: 4px;
    font-family: Consolas, monospace;
    font-size: 12px;
    color: #e9d5ff;
  }

  .foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
</style>
