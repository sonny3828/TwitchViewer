<script lang="ts">
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { isTauri, waitForWebUiRestartAndReload } from "../lib/bridge";
  import { appStore } from "../lib/store.svelte";
  import { t } from "../i18n/index.svelte";
  import type { UpdateInfo } from "../lib/types";

  interface Props {
    info: UpdateInfo;
  }

  let { info }: Props = $props();

  let started = $state(false);
  let errorMsg = $state<string | null>(null);

  const progress = $derived(appStore.updateProgress);
  const percent = $derived(progress?.percent ?? 0);
  const stage = $derived(progress?.stage ?? "downloading");

  async function runMandatoryUpdate() {
    errorMsg = null;
    started = true;
    appStore.updateProgress = {
      stage: "downloading",
      percent: 0,
      downloaded_bytes: 0,
      total_bytes: info.asset_size,
      error: null,
    };
    try {
      await api.downloadAndInstallUpdate();
      if (!isTauri) {
        waitForWebUiRestartAndReload();
      }
    } catch (e) {
      errorMsg = String(e);
    }
  }

  function formatMb(bytes: number): string {
    return (bytes / (1024 * 1024)).toFixed(2);
  }

  function stageLabel(s: string, pct: number): string {
    switch (s) {
      case "downloading":
        return t("updater.stage.downloading", { percent: pct });
      case "verifying":
        return t("updater.stage.verifying");
      case "installing":
        return t("updater.stage.installing");
      default:
        return t("updater.stage.error");
    }
  }

  onMount(() => {
    if (!started) {
      runMandatoryUpdate();
    }
  });
</script>

<!-- Blocking modal: intentionally no close button, no "Later" button, no backdrop dismiss -->
<div class="blocking-backdrop">
  <div class="forced-modal" role="alertdialog" aria-modal="true">
    <div class="icon-row">
      <span class="warn-pill">
        {t("updater.forced.badge", { count: info.versions_behind })}
      </span>
    </div>

    <h2>{t("updater.forced.title")}</h2>

    <p class="desc">
      {t("updater.forced.desc", {
        current: info.current_version,
        latest: info.latest_version,
        count: info.versions_behind,
      })}
    </p>

    <div class="version-box">
      <span class="ver-old">v{info.current_version}</span>
      <span class="arrow">→</span>
      <span class="ver-new">v{info.latest_version}</span>
      <span class="mode-chip">
        {info.install_mode === "installed"
          ? t("updater.mode.installed")
          : t("updater.mode.portable")}
      </span>
    </div>

    <div class="progress-block">
      <div class="progress-head">
        <span class="stage">{stageLabel(stage, percent)}</span>
        {#if progress && progress.total_bytes > 0}
          <span class="bytes">
            {formatMb(progress.downloaded_bytes)} / {formatMb(progress.total_bytes)} MB
          </span>
        {/if}
      </div>
      <div class="bar-track">
        <div
          class="bar-fill"
          class:verifying={stage === "verifying"}
          class:installing={stage === "installing"}
          style:width="{percent}%"
        ></div>
      </div>
      <span class="sha-note">🔒 {t("updater.forced.sha_note")}</span>
    </div>

    {#if errorMsg || progress?.error}
      <div class="err-box">
        <p>{errorMsg ?? progress?.error}</p>
        <button class="primary" onclick={runMandatoryUpdate}>
          ⟳ {t("updater.btn.retry")}
        </button>
      </div>
    {/if}
  </div>
</div>

<style>
  .blocking-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(8, 8, 12, 0.88);
    backdrop-filter: blur(4px);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 120;
    padding: 20px;
  }

  .forced-modal {
    width: 100%;
    max-width: 480px;
    background: var(--surface);
    border: 1px solid rgba(245, 158, 11, 0.55);
    border-radius: 12px;
    padding: 22px 24px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    box-shadow: 0 20px 50px rgba(0, 0, 0, 0.6);
  }

  .icon-row {
    display: flex;
    align-items: center;
  }

  .warn-pill {
    background: rgba(245, 158, 11, 0.18);
    border: 1px solid rgba(245, 158, 11, 0.5);
    color: #fcd34d;
    font-size: 11px;
    font-weight: 700;
    padding: 3px 10px;
    border-radius: 999px;
  }

  h2 {
    font-size: 17px;
    font-weight: 700;
    color: var(--text);
  }

  .desc {
    font-size: 13px;
    color: var(--text-muted);
    line-height: 1.5;
  }

  .version-box {
    display: flex;
    align-items: center;
    gap: 10px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 10px 12px;
    font-size: 13px;
  }

  .ver-old {
    color: var(--text-muted);
    font-family: Consolas, monospace;
  }

  .arrow {
    color: var(--text-muted);
  }

  .ver-new {
    color: #86efac;
    font-weight: 700;
    font-family: Consolas, monospace;
  }

  .mode-chip {
    margin-left: auto;
    font-size: 11px;
    color: var(--text-muted);
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 1px 8px;
  }

  .progress-block {
    display: flex;
    flex-direction: column;
    gap: 7px;
  }

  .progress-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
  }

  .stage {
    color: var(--text);
    font-weight: 600;
  }

  .bytes {
    color: var(--text-muted);
    font-family: Consolas, monospace;
    font-size: 11px;
  }

  .bar-track {
    width: 100%;
    height: 10px;
    border-radius: 999px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    background: var(--accent);
    transition: width 180ms ease;
  }

  .bar-fill.verifying {
    background: #38bdf8;
  }

  .bar-fill.installing {
    background: #22c55e;
  }

  .sha-note {
    font-size: 11px;
    color: var(--text-muted);
  }

  .err-box {
    background: rgba(239, 68, 68, 0.14);
    border: 1px solid rgba(239, 68, 68, 0.45);
    border-radius: 8px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    font-size: 12px;
    color: #fca5a5;
  }

  .err-box button {
    align-self: flex-start;
  }
</style>
