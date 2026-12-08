<script lang="ts">
  import { onMount } from "svelte";
  import { bridgeOpenUrl as openUrl } from "../lib/bridge";
  import { appStore } from "../lib/store.svelte";
  import { i18n, t } from "../i18n/index.svelte";
  import type { LogCategory } from "../lib/types";

  let categoryFilter = $state<"all" | LogCategory>("all");

  onMount(() => {
    appStore.refreshLogs();
  });

  const snapshot = $derived(appStore.snapshot);
  const debugMode = $derived(Boolean(snapshot?.config.system.debug_mode));
  const todayKey = new Date().toISOString().slice(0, 10);

  const todayStats = $derived(
    snapshot?.stats.daily[todayKey] ?? {
      points_earned: 0,
      minutes_watched: 0,
      bonus_chests_claimed: 0,
      drops_claimed: 0,
      giveaways_detected: 0,
      giveaways_participated: 0,
    },
  );
  const totalStats = $derived(
    snapshot?.stats.totals ?? {
      points_earned: 0,
      minutes_watched: 0,
      bonus_chests_claimed: 0,
      drops_claimed: 0,
      giveaways_detected: 0,
      giveaways_participated: 0,
    },
  );

  const filteredLogs = $derived.by(() => {
    const logs = snapshot?.logs ?? [];
    const visibleLogs = debugMode ? logs : logs.filter((l) => !l.is_debug);
    const list =
      categoryFilter === "all"
        ? visibleLogs
        : visibleLogs.filter((l) => l.category === categoryFilter);
    return [...list].reverse();
  });

  function formatDuration(mins: number): string {
    const h = Math.floor(mins / 60);
    const m = mins % 60;
    return h > 0 ? `${h}h ${m}m` : `${m} min`;
  }

  function catLabel(c: LogCategory): string {
    switch (c) {
      case "points":
        return t("logs.cat.points");
      case "drops":
        return t("logs.cat.drops");
      case "giveaways":
        return t("logs.cat.giveaways");
      case "live_status":
        return t("logs.cat.live");
      case "error":
        return t("logs.cat.error");
      default:
        return t("logs.cat.system");
    }
  }
</script>

<section class="stats-tab">
  <div class="kpi-grid">
    <div class="kpi">
      <span class="label">{t("stats.points.label")}</span>
      <strong class="val">
        +{todayStats.points_earned.toLocaleString(i18n.localeTag)}
      </strong>
      <span class="sub">
        {t("stats.points.sub", {
          total: totalStats.points_earned.toLocaleString(i18n.localeTag),
          chests: totalStats.bonus_chests_claimed,
        })}
      </span>
    </div>

    <div class="kpi">
      <span class="label">{t("stats.watch.label")}</span>
      <strong class="val">{formatDuration(todayStats.minutes_watched)}</strong>
      <span class="sub">
        {t("stats.watch.sub", {
          total: formatDuration(totalStats.minutes_watched),
        })}
      </span>
    </div>

    <div class="kpi">
      <span class="label">{t("stats.giveaways.label")}</span>
      <strong class="val">
        {todayStats.giveaways_detected} / {todayStats.giveaways_participated}
      </strong>
      <span class="sub">
        {t("stats.giveaways.sub", {
          det: totalStats.giveaways_detected,
          part: totalStats.giveaways_participated,
        })}
      </span>
    </div>

    <div class="kpi">
      <span class="label">{t("stats.drops.label")}</span>
      <strong class="val">{todayStats.drops_claimed}</strong>
      <span class="sub">
        {t("stats.drops.sub", { total: totalStats.drops_claimed })}
      </span>
    </div>

    <div class="kpi">
      <span class="label">{t("stats.ram.label")}</span>
      <strong class="val">
        {snapshot
          ? t("app.ram_unit", { mb: snapshot.memory.working_set_mb.toFixed(1) })
          : "—"}
      </strong>
      <span class="sub">
        {t("stats.ram.sub", {
          mb: snapshot?.memory.private_bytes_mb.toFixed(1) ?? "—",
        })}
      </span>
    </div>
  </div>

  <div class="logs-panel">
    <div class="logs-header">
      <div class="logs-title-group">
        <h2>{t("logs.title", { count: filteredLogs.length })}</h2>
        {#if debugMode}
          <span class="debug-active-pill">{t("logs.debug_active_pill")}</span>
        {/if}
      </div>
      <div class="filter-bar">
        <button class:active={categoryFilter === "all"} onclick={() => (categoryFilter = "all")}>
          {t("logs.filter.all")}
        </button>
        <button class:active={categoryFilter === "points"} onclick={() => (categoryFilter = "points")}>
          {t("logs.filter.points")}
        </button>
        <button class:active={categoryFilter === "drops"} onclick={() => (categoryFilter = "drops")}>
          {t("logs.filter.drops")}
        </button>
        <button class:active={categoryFilter === "giveaways"} onclick={() => (categoryFilter = "giveaways")}>
          {t("logs.filter.giveaways")}
        </button>
        <button class:active={categoryFilter === "live_status"} onclick={() => (categoryFilter = "live_status")}>
          {t("logs.filter.live")}
        </button>
        <button class:active={categoryFilter === "system"} onclick={() => (categoryFilter = "system")}>
          {t("logs.filter.system")}
        </button>
        <button class:active={categoryFilter === "error"} onclick={() => (categoryFilter = "error")}>
          {t("logs.filter.error")}
        </button>
      </div>
    </div>

    <div class="log-list">
      {#if filteredLogs.length === 0}
        <p class="empty-log">{t("logs.empty")}</p>
      {:else}
        {#each filteredLogs as log (log.id)}
          <div
            class="log-row"
            class:is-error={log.category === "error"}
            class:is-debug={Boolean(log.is_debug)}
          >
            <span class="ts">
              {new Date(log.timestamp).toLocaleTimeString(i18n.localeTag)}
            </span>
            <span class="cat-badge cat-{log.category}">{catLabel(log.category)}</span>
            {#if log.is_debug}
              <span class="debug-badge">{t("logs.badge.debug")}</span>
            {/if}
            <span class="msg">{log.message}</span>

            {#if log.category === "giveaways" && log.channel_login}
              <div class="gw-actions">
                {#if log.giveaway_auto_sent !== null}
                  <span class="mode-badge" class:auto={log.giveaway_auto_sent}>
                    {log.giveaway_auto_sent ? t("logs.gw.auto") : t("logs.gw.manual")}
                  </span>
                {/if}
                <button
                  class="open-btn"
                  onclick={() => openUrl(`https://twitch.tv/${log.channel_login}`)}
                >
                  {t("logs.gw.open_stream")}
                </button>
              </div>
            {/if}
          </div>
        {/each}
      {/if}
    </div>
  </div>
</section>

<style>
  .stats-tab {
    display: flex;
    flex-direction: column;
    gap: 12px;
    height: 100%;
    min-height: 0;
  }

  .kpi-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(175px, 1fr));
    gap: 10px;
  }

  .kpi {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .kpi .label {
    font-size: 11px;
    color: var(--text-muted);
    text-transform: uppercase;
    letter-spacing: 0.4px;
  }

  .kpi .val {
    font-size: 20px;
    font-weight: 700;
  }

  .kpi .sub {
    font-size: 11px;
    color: var(--text-muted);
  }

  .logs-panel {
    flex: 1;
    min-height: 0;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .logs-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .logs-header h2 {
    font-size: 14px;
  }

  .logs-title-group {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .debug-active-pill {
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.3px;
    text-transform: uppercase;
    padding: 2px 7px;
    border-radius: 999px;
    background: rgba(99, 102, 241, 0.16);
    border: 1px solid rgba(129, 140, 248, 0.4);
    color: #c7d2fe;
  }

  .filter-bar {
    display: flex;
    gap: 5px;
    flex-wrap: wrap;
  }

  .filter-bar button {
    font-size: 12px;
    padding: 4px 9px;
  }

  .filter-bar button.active {
    border-color: var(--accent);
    background: rgba(145, 70, 255, 0.2);
    color: #fff;
  }

  .log-list {
    flex: 1;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 12px;
  }

  .log-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 8px;
    background: var(--bg);
    border-radius: 6px;
    flex-wrap: wrap;
  }

  .log-row.is-error {
    border-left: 3px solid var(--red);
  }

  .log-row.is-debug {
    border-left: 2px solid rgba(129, 140, 248, 0.5);
    opacity: 0.88;
  }

  .debug-badge {
    font-size: 9px;
    font-weight: 700;
    letter-spacing: 0.4px;
    padding: 1px 5px;
    border-radius: 4px;
    text-transform: uppercase;
    flex-shrink: 0;
    background: rgba(99, 102, 241, 0.18);
    border: 1px solid rgba(129, 140, 248, 0.38);
    color: #c7d2fe;
  }

  .ts {
    font-family: Consolas, monospace;
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .cat-badge {
    font-size: 10px;
    font-weight: 700;
    padding: 1px 6px;
    border-radius: 4px;
    text-transform: uppercase;
    flex-shrink: 0;
    background: var(--surface-2);
    color: var(--text-muted);
  }

  .cat-points {
    background: rgba(34, 197, 94, 0.16);
    color: #86efac;
  }
  .cat-drops {
    background: rgba(145, 70, 255, 0.22);
    color: #d8b4fe;
  }
  .cat-giveaways {
    background: rgba(245, 158, 11, 0.18);
    color: #fcd34d;
  }
  .cat-live_status {
    background: rgba(56, 189, 248, 0.18);
    color: #7dd3fc;
  }
  .cat-error {
    background: rgba(239, 68, 68, 0.18);
    color: #fca5a5;
  }

  .msg {
    flex: 1;
    min-width: 180px;
  }

  .gw-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .mode-badge {
    font-size: 10px;
    font-weight: 700;
    padding: 2px 6px;
    border-radius: 4px;
    background: var(--surface-2);
    color: var(--text-muted);
  }

  .mode-badge.auto {
    background: rgba(34, 197, 94, 0.18);
    color: #86efac;
  }

  .open-btn {
    font-size: 11px;
    padding: 3px 8px;
    border-color: var(--accent);
  }

  .empty-log {
    color: var(--text-muted);
    padding: 16px;
    text-align: center;
  }
</style>
