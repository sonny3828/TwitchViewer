<script lang="ts">
  import { api } from "../lib/api";
  import { isTauri, waitForWebUiRestartAndReload } from "../lib/bridge";
  import { appStore } from "../lib/store.svelte";
  import { t } from "../i18n/index.svelte";
  import type { UpdateInfo } from "../lib/types";

  interface Props {
    info: UpdateInfo;
  }

  let { info }: Props = $props();

  const progress = $derived(appStore.updateProgress);
  const busy = $derived(
    Boolean(appStore.updater?.update_in_progress) ||
      (progress !== null && progress.stage !== "error"),
  );

  function viewReleaseNotes() {
    appStore.openPatchNotes(
      {
        version: info.latest_version,
        notes_en: info.notes_en,
        notes_fr: info.notes_fr,
        release_url: info.release_url,
      },
      false,
    );
  }

  async function startUpdate() {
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
      appStore.setError(e);
    }
  }

  function stageLabel(stage: string, percent: number): string {
    switch (stage) {
      case "downloading":
        return t("updater.stage.downloading", { percent });
      case "verifying":
        return t("updater.stage.verifying");
      case "installing":
        return t("updater.stage.installing");
      default:
        return t("updater.stage.error");
    }
  }
</script>

<div class="update-banner">
  <div class="left">
    <span class="badge">v{info.latest_version}</span>
    <span class="msg">
      {t("updater.banner.title", { version: info.latest_version })}
    </span>
    <span class="behind">
      {info.versions_behind === 1
        ? t("updater.behind.one")
        : t("updater.behind.other", { count: info.versions_behind })}
    </span>
  </div>

  {#if busy && progress}
    <div class="progress-wrap">
      <div class="bar-track">
        <div class="bar-fill" style:width="{progress.percent}%"></div>
      </div>
      <span class="stage-txt">
        {stageLabel(progress.stage, progress.percent)}
      </span>
    </div>
  {:else}
    <div class="actions">
      <button class="small" onclick={viewReleaseNotes}>
        {t("updater.btn.view_notes")}
      </button>
      <button class="primary small" onclick={startUpdate}>
        {t("updater.btn.update_now")}
      </button>
      <button
        class="small ghost"
        onclick={() => (appStore.updateBannerDismissed = true)}
      >
        {t("updater.btn.later")}
      </button>
    </div>
  {/if}
</div>

<style>
  .update-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 8px 12px;
    border-radius: 8px;
    background: rgba(145, 71, 255, 0.14);
    border: 1px solid rgba(145, 71, 255, 0.45);
    font-size: 12px;
    flex-wrap: wrap;
  }

  .left {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .badge {
    background: var(--accent);
    color: #fff;
    font-weight: 700;
    font-size: 11px;
    padding: 1px 7px;
    border-radius: 999px;
  }

  .msg {
    font-weight: 600;
    color: var(--text);
  }

  .behind {
    color: var(--text-muted);
    font-size: 11px;
  }

  .actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .ghost {
    background: transparent;
    border-color: transparent;
    color: var(--text-muted);
  }

  .ghost:hover {
    color: var(--text);
  }

  .progress-wrap {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 240px;
  }

  .bar-track {
    flex: 1;
    height: 7px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.12);
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    background: var(--accent);
    transition: width 180ms ease;
  }

  .stage-txt {
    font-size: 11px;
    color: #e9d5ff;
    white-space: nowrap;
  }
</style>
