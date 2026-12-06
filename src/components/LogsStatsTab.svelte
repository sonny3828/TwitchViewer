<script lang="ts">
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { appStore } from "../lib/store.svelte";
  import type { LogCategory } from "../lib/types";

  let categoryFilter = $state<"all" | LogCategory>("all");

  const snapshot = $derived(appStore.snapshot);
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
    const list =
      categoryFilter === "all"
        ? logs
        : logs.filter((l) => l.category === categoryFilter);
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
        return "Points";
      case "drops":
        return "Drops";
      case "giveaways":
        return "Giveaways";
      case "live_status":
        return "Live";
      case "error":
        return "Erreur";
      default:
        return "Système";
    }
  }
</script>

<section class="stats-tab">
  <div class="kpi-grid">
    <div class="kpi">
      <span class="label">Points récoltés</span>
      <strong class="val">+{todayStats.points_earned.toLocaleString("fr-FR")}</strong>
      <span class="sub">Total : {totalStats.points_earned.toLocaleString("fr-FR")} pts ({totalStats.bonus_chests_claimed} coffres)</span>
    </div>

    <div class="kpi">
      <span class="label">Temps de visionnage</span>
      <strong class="val">{formatDuration(todayStats.minutes_watched)}</strong>
      <span class="sub">Total : {formatDuration(totalStats.minutes_watched)}</span>
    </div>

    <div class="kpi">
      <span class="label">Giveaways</span>
      <strong class="val">{todayStats.giveaways_detected} / {todayStats.giveaways_participated}</strong>
      <span class="sub">Détectés / Participés (Total : {totalStats.giveaways_detected} / {totalStats.giveaways_participated})</span>
    </div>

    <div class="kpi">
      <span class="label">Twitch Drops</span>
      <strong class="val">{todayStats.drops_claimed}</strong>
      <span class="sub">Total réclamés : {totalStats.drops_claimed}</span>
    </div>

    <div class="kpi">
      <span class="label">RAM Processus Rust</span>
      <strong class="val">{snapshot?.memory.working_set_mb.toFixed(1) ?? "—"} Mo</strong>
      <span class="sub">Privée : {snapshot?.memory.private_bytes_mb.toFixed(1) ?? "—"} Mo</span>
    </div>
  </div>

  <div class="logs-panel">
    <div class="logs-header">
      <h2>Journal d'activité en temps réel ({filteredLogs.length})</h2>
      <div class="filter-bar">
        <button class:active={categoryFilter === "all"} onclick={() => (categoryFilter = "all")}>Tous</button>
        <button class:active={categoryFilter === "points"} onclick={() => (categoryFilter = "points")}>Points</button>
        <button class:active={categoryFilter === "drops"} onclick={() => (categoryFilter = "drops")}>Drops</button>
        <button class:active={categoryFilter === "giveaways"} onclick={() => (categoryFilter = "giveaways")}>Giveaways</button>
        <button class:active={categoryFilter === "live_status"} onclick={() => (categoryFilter = "live_status")}>Statuts Live</button>
        <button class:active={categoryFilter === "error"} onclick={() => (categoryFilter = "error")}>Erreurs</button>
      </div>
    </div>

    <div class="log-list">
      {#if filteredLogs.length === 0}
        <p class="empty-log">Aucun événement dans cette catégorie.</p>
      {:else}
        {#each filteredLogs as log (log.id)}
          <div class="log-row" class:is-error={log.category === "error"}>
            <span class="ts">{new Date(log.timestamp).toLocaleTimeString("fr-FR")}</span>
            <span class="cat-badge cat-{log.category}">{catLabel(log.category)}</span>
            <span class="msg">{log.message}</span>

            {#if log.category === "giveaways" && log.channel_login}
              <div class="gw-actions">
                {#if log.giveaway_auto_sent !== null}
                  <span class="mode-badge" class:auto={log.giveaway_auto_sent}>
                    {log.giveaway_auto_sent ? "Envoyé auto" : "Manuel"}
                  </span>
                {/if}
                <button
                  class="open-btn"
                  onclick={() => openUrl(`https://twitch.tv/${log.channel_login}`)}
                >
                  Ouvrir le stream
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
