<script lang="ts">
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import type {
    ChannelConfig,
    ChannelRuntimeState,
    WatchGoalAction,
  } from "../lib/types";

  interface Props {
    channel: ChannelConfig;
    runtime: ChannelRuntimeState | undefined;
    globalAutoSend: boolean;
    index: number;
    total: number;
    onMove: (from: number, to: number) => void;
    onDragStart: (idx: number) => void;
    onDragOver: (e: DragEvent, idx: number) => void;
    onDrop: (idx: number) => void;
  }

  let {
    channel,
    runtime,
    globalAutoSend,
    index,
    total,
    onMove,
    onDragStart,
    onDragOver,
    onDrop,
  }: Props = $props();

  let editingGoal = $state(false);
  let goalMinutes = $state(120);
  let goalAction = $state<WatchGoalAction>("notify_and_switch");

  const isLive = $derived(runtime?.is_live ?? false);
  const isWatching = $derived(runtime?.is_watching ?? false);
  const points = $derived(runtime?.points_balance ?? null);
  const sessionGain = $derived(runtime?.points_session_gain ?? 0);
  const effectiveAutoSend = $derived(
    channel.giveaway_auto_send === null
      ? globalAutoSend
      : channel.giveaway_auto_send,
  );

  function autoSendLabel(): string {
    if (channel.giveaway_auto_send === null) {
      return `Auto: ${globalAutoSend ? "ON (global)" : "OFF (global)"}`;
    }
    return channel.giveaway_auto_send ? "Auto: ON" : "Auto: OFF";
  }

  async function toggleEnabled() {
    try {
      await api.updateChannelSettings({
        channelId: channel.channel_id,
        enabled: !channel.enabled,
      });
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function toggleGiveawayMonitor() {
    try {
      await api.updateChannelSettings({
        channelId: channel.channel_id,
        giveawayMonitor: !channel.giveaway_monitor,
      });
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function cycleAutoSend() {
    // null (inherit) -> true -> false -> null
    const next: boolean | null =
      channel.giveaway_auto_send === null
        ? true
        : channel.giveaway_auto_send === true
          ? false
          : null;
    try {
      await api.updateChannelSettings({
        channelId: channel.channel_id,
        giveawayAutoSend: next,
      });
    } catch (e) {
      appStore.setError(e);
    }
  }

  function openGoalEditor() {
    goalMinutes = channel.watch_goal?.target_minutes ?? 120;
    goalAction = channel.watch_goal?.action_on_complete ?? "notify_and_switch";
    editingGoal = !editingGoal;
  }

  async function saveGoal() {
    try {
      await api.updateChannelSettings({
        channelId: channel.channel_id,
        watchGoal: {
          target_minutes: Math.max(5, Number(goalMinutes) || 60),
          action_on_complete: goalAction,
        },
        resetWatchGoalProgress: false,
      });
      editingGoal = false;
      appStore.notify(`Objectif de temps mis à jour pour ${channel.display_name}.`);
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function clearGoal() {
    try {
      await api.updateChannelSettings({
        channelId: channel.channel_id,
        watchGoal: null,
        resetWatchGoalProgress: true,
      });
      editingGoal = false;
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function removeSelf() {
    try {
      await api.removeChannel(channel.channel_id);
      appStore.notify(`Chaîne ${channel.display_name} supprimée.`);
    } catch (e) {
      appStore.setError(e);
    }
  }

  function formatNumber(n: number): string {
    return n.toLocaleString("fr-FR");
  }
</script>

<div
  class="row-card"
  class:disabled={!channel.enabled}
  class:watching={isWatching}
  draggable="true"
  ondragstart={() => onDragStart(index)}
  ondragover={(e) => onDragOver(e, index)}
  ondrop={() => onDrop(index)}
  role="listitem"
>
  <div class="left">
    <div class="prio-col">
      <button
        class="tiny"
        title="Monter en priorité"
        disabled={index === 0}
        onclick={() => onMove(index, index - 1)}>▲</button
      >
      <span class="prio-num">#{index + 1}</span>
      <button
        class="tiny"
        title="Descendre en priorité"
        disabled={index === total - 1}
        onclick={() => onMove(index, index + 1)}>▼</button
      >
    </div>

    <!-- Pastille de statut verte (en ligne) ou rouge (hors ligne) -->
    <span
      class="status-dot"
      class:online={isLive}
      title={isLive ? "En ligne" : "Hors ligne"}
    ></span>

    {#if channel.avatar_url}
      <img class="avatar" src={channel.avatar_url} alt={channel.display_name} />
    {:else}
      <div class="avatar placeholder">
        {channel.display_name.slice(0, 2).toUpperCase()}
      </div>
    {/if}

    <div class="info">
      <div class="title-line">
        <button
          class="name-link"
          title="Ouvrir la chaîne sur Twitch"
          onclick={() => openUrl(`https://twitch.tv/${channel.login}`)}
        >
          {channel.display_name}
        </button>

        {#if isLive && isWatching}
          <span
            class="badge watching-badge"
            title="Couche 1 : heartbeats Spade minute-watched actifs (Points de chaîne & Drops)"
          >
            Visionnage actif (Points/Drops)
          </span>
        {/if}
        {#if isLive && runtime?.irc_joined}
          <span
            class="badge irc-badge"
            title="Couche 2 : présent dans le chat IRC (Watchtime bots tiers & Détection Giveaway)"
          >
            Présent chat (Watchtime/Giveaway)
          </span>
        {/if}
        {#if isLive && runtime?.watch_streak_loan_active}
          <span
            class="badge streak-badge"
            title="Prêt temporaire de slot Spade (7 min) pour valider la Watch Streak Twitch"
          >
            Watch Streak ({runtime.watch_streak_watched_minutes}/7 min)
          </span>
        {/if}
        {#if isLive && runtime?.has_active_drops}
          <span class="badge drops-badge">DROPS</span>
        {/if}
      </div>

      {#if isLive}
        <div class="meta">
          <span class="game">{runtime?.game_name ?? "En direct"}</span>
          {#if runtime?.title}
            <span class="sep">•</span>
            <span class="stream-title" title={runtime.title}>{runtime.title}</span>
          {/if}
        </div>
        <div class="submeta">
          {#if runtime?.viewer_count != null}
            <span>{formatNumber(runtime.viewer_count)} viewers</span>
          {/if}
          {#if (runtime?.session_watched_minutes ?? 0) > 0}
            <span>• Session : {runtime?.session_watched_minutes} min</span>
          {/if}
          {#if channel.watch_goal}
            <span>
              • Objectif : {runtime?.watch_goal_accumulated_minutes ?? 0}/{channel.watch_goal.target_minutes} min
              {runtime?.watch_goal_completed ? "✓" : ""}
            </span>
          {/if}
        </div>
      {:else}
        <div class="meta offline-text">
          Hors ligne
          {#if channel.watch_goal}
            • Objectif : {runtime?.watch_goal_accumulated_minutes ?? 0}/{channel.watch_goal.target_minutes} min
          {/if}
        </div>
      {/if}
    </div>
  </div>

  <!-- Points de chaîne TOUJOURS affichés (en ligne ET hors ligne) -->
  <div class="right">
    <div class="points-box" title="Solde de points de chaîne (affiché même hors ligne)">
      <div class="points-val">
        {points !== null ? `${formatNumber(points)} pts` : "— pts"}
      </div>
      {#if sessionGain > 0}
        <div class="points-gain">+{formatNumber(sessionGain)} pts</div>
      {:else}
        <div class="points-sub">{isLive ? "Live" : "Hors ligne"}</div>
      {/if}
    </div>

    <div class="controls">
      <button
        class="chip"
        class:chip-on={channel.giveaway_monitor}
        title="Activer/désactiver la détection giveaway chat IRC sur cette chaîne"
        onclick={toggleGiveawayMonitor}
      >
        GW: {channel.giveaway_monitor ? "ON" : "OFF"}
      </button>

      <button
        class="chip"
        class:chip-on={effectiveAutoSend && channel.giveaway_monitor}
        disabled={!channel.giveaway_monitor}
        title="Cliquer pour basculer Auto-envoi chat : Global -> ON -> OFF"
        onclick={cycleAutoSend}
      >
        {autoSendLabel()}
      </button>

      <button
        class="chip"
        class:chip-on={channel.watch_goal !== null}
        title="Définir un objectif de temps de visionnage"
        onclick={openGoalEditor}
      >
        ⏱
      </button>

      <button
        class="chip"
        class:chip-on={channel.enabled}
        title={channel.enabled ? "Désactiver cette chaîne" : "Activer cette chaîne"}
        onclick={toggleEnabled}
      >
        {channel.enabled ? "Actif" : "Inactif"}
      </button>

      <button class="chip danger" title="Supprimer la chaîne" onclick={removeSelf}>
        ✕
      </button>
    </div>
  </div>
</div>

{#if editingGoal}
  <div class="goal-editor">
    <label>
      Objectif (minutes) :
      <input type="number" min="5" max="10000" bind:value={goalMinutes} />
    </label>
    <label>
      Action à l'atteinte :
      <select bind:value={goalAction}>
        <option value="notify_and_switch">Notifier et basculer sur la chaîne suivante</option>
        <option value="notify_only">Notifier uniquement</option>
      </select>
    </label>
    <button class="primary" onclick={saveGoal}>Enregistrer</button>
    {#if channel.watch_goal}
      <button onclick={clearGoal}>Supprimer l'objectif</button>
    {/if}
    <button onclick={() => (editingGoal = false)}>Annuler</button>
  </div>
{/if}

<style>
  .row-card {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 10px 12px;
    flex-wrap: wrap;
  }

  .row-card.watching {
    border-color: var(--accent);
  }

  .row-card.disabled {
    opacity: 0.55;
  }

  .left {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    flex: 1 1 320px;
  }

  .prio-col {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 1px;
    width: 28px;
  }

  .prio-num {
    font-size: 11px;
    color: var(--text-muted);
  }

  .tiny {
    padding: 0 4px;
    font-size: 9px;
    line-height: 1.3;
    border-radius: 4px;
  }

  .tiny:disabled {
    opacity: 0.3;
    cursor: default;
  }

  .status-dot {
    width: 11px;
    height: 11px;
    border-radius: 50%;
    flex-shrink: 0;
    background: var(--red);
  }

  .status-dot.online {
    background: var(--green);
  }

  .avatar {
    width: 36px;
    height: 36px;
    border-radius: 50%;
    object-fit: cover;
    flex-shrink: 0;
    background: var(--surface-2);
  }

  .avatar.placeholder {
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 12px;
    font-weight: 700;
    color: var(--text-muted);
  }

  .info {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .title-line {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .name-link {
    background: none;
    border: none;
    padding: 0;
    color: var(--text);
    font-weight: 700;
    font-size: 14px;
  }

  .name-link:hover {
    color: var(--accent-hover);
    text-decoration: underline;
  }

  .badge {
    font-size: 10px;
    font-weight: 700;
    padding: 1px 6px;
    border-radius: 4px;
    letter-spacing: 0.3px;
  }

  .watching-badge {
    background: rgba(145, 70, 255, 0.25);
    color: #d8b4fe;
    border: 1px solid var(--accent);
  }

  .drops-badge {
    background: rgba(34, 197, 94, 0.16);
    color: #86efac;
    border: 1px solid var(--green);
  }

  .irc-badge {
    background: rgba(56, 189, 248, 0.15);
    color: #7dd3fc;
    border: 1px solid #38bdf8;
  }

  .streak-badge {
    background: rgba(245, 158, 11, 0.18);
    color: #fcd34d;
    border: 1px solid var(--amber);
  }

  .meta {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .game {
    color: #c4b5fd;
    font-weight: 600;
  }

  .stream-title {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .submeta {
    font-size: 11px;
    color: var(--text-muted);
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }

  .offline-text {
    color: var(--text-muted);
  }

  .right {
    display: flex;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }

  .points-box {
    min-width: 105px;
    text-align: right;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 4px 9px;
  }

  .points-val {
    font-weight: 700;
    font-size: 13px;
    color: var(--text);
  }

  .points-gain {
    font-size: 11px;
    color: var(--green);
    font-weight: 600;
  }

  .points-sub {
    font-size: 11px;
    color: var(--text-muted);
  }

  .controls {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
  }

  .chip {
    font-size: 11px;
    padding: 4px 8px;
    border-radius: 5px;
  }

  .chip-on {
    border-color: var(--accent);
    background: rgba(145, 70, 255, 0.18);
    color: #fff;
  }

  .chip.danger:hover {
    border-color: var(--red);
    color: #fca5a5;
  }

  .goal-editor {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    background: var(--surface-2);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 8px 12px;
    margin-top: -4px;
    font-size: 12px;
  }

  .goal-editor input {
    width: 82px;
    margin-left: 6px;
  }

  .goal-editor select {
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 5px 8px;
    margin-left: 6px;
  }
</style>
