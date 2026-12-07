<script lang="ts">
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import { i18n, t } from "../i18n/index.svelte";
  import type {
    ChannelConfig,
    ChannelRuntimeState,
    WatchGoalAction,
  } from "../lib/types";

  interface Props {
    channel: ChannelConfig;
    runtime: ChannelRuntimeState | undefined;
    globalAutoSend: boolean;
    autoClaimBonusChests: boolean;
    nowSec: number;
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
    autoClaimBonusChests,
    nowSec,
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
  const isSubscribed = $derived(runtime?.is_subscribed ?? false);
  const subTier = $derived(runtime?.sub_tier ?? null);
  const points = $derived(runtime?.points_balance ?? null);
  const sessionGain = $derived(runtime?.points_session_gain ?? 0);
  const effectiveAutoSend = $derived(
    channel.giveaway_auto_send === null
      ? globalAutoSend
      : channel.giveaway_auto_send,
  );

  const subBadgeLabel = $derived.by(() => {
    if (subTier !== null) {
      return t("channel.badge.sub_tier", { tier: subTier });
    }
    return t("channel.badge.sub");
  });

  const subTooltip = $derived.by(() => {
    const rawMult =
      subTier === 3 ? "2.0" : subTier === 2 ? "1.4" : "1.2";
    const mult = i18n.lang === "fr" ? rawMult.replace(".", ",") : rawMult;
    if (subTier !== null) {
      return t("channel.badge.sub_tier_tip", { tier: subTier, mult });
    }
    return t("channel.badge.sub_tip", { mult });
  });

  const hourlyEstimate = $derived.by(() => {
    const passive = !isSubscribed
      ? 120
      : subTier === 3
        ? 240
        : subTier === 2
          ? 168
          : 144;
    const chests = !autoClaimBonusChests
      ? 0
      : !isSubscribed
        ? 200
        : subTier === 3
          ? 400
          : subTier === 2
            ? 280
            : 240;
    const total = passive + chests;
    const tooltip = autoClaimBonusChests
      ? t("channel.rate.tooltip_full", { passive, chests })
      : t("channel.rate.tooltip_watch_only", { passive });
    return { total, passive, chests, tooltip };
  });

  const activeWatchSecs = $derived.by(() => {
    if (!isLive || !runtime) return 0;
    const base = runtime.watching_accumulated_secs ?? 0;
    const live =
      runtime.watching_since !== null
        ? Math.max(0, nowSec - runtime.watching_since)
        : 0;
    return base + live;
  });

  const ircPresenceSecs = $derived.by(() => {
    if (!isLive || !runtime) return 0;
    const base = runtime.irc_accumulated_secs ?? 0;
    const live =
      runtime.irc_since !== null ? Math.max(0, nowSec - runtime.irc_since) : 0;
    return base + live;
  });

  function formatElapsed(totalSecs: number): string {
    const s = Math.max(0, Math.floor(totalSecs));
    const hrs = Math.floor(s / 3600);
    const mins = Math.floor((s % 3600) / 60);
    const secs = s % 60;
    const pad = (n: number) => String(n).padStart(2, "0");
    if (hrs > 0) {
      return `${pad(hrs)}:${pad(mins)}:${pad(secs)}`;
    }
    return `${mins}m ${pad(secs)}s`;
  }

  function autoSendLabel(): string {
    if (channel.giveaway_auto_send === null) {
      return globalAutoSend
        ? t("channel.chip.auto_global_on")
        : t("channel.chip.auto_global_off");
    }
    return channel.giveaway_auto_send
      ? t("channel.chip.auto_on")
      : t("channel.chip.auto_off");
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
      appStore.notify(t("channels.toast.goal_saved", { name: channel.display_name }));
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
      appStore.notify(t("channels.toast.removed", { name: channel.display_name }));
    } catch (e) {
      appStore.setError(e);
    }
  }

  function formatNumber(n: number): string {
    return n.toLocaleString(i18n.localeTag);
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
        title={t("channel.prio.up")}
        disabled={index === 0}
        onclick={() => onMove(index, index - 1)}>▲</button
      >
      <span class="prio-num">#{index + 1}</span>
      <button
        class="tiny"
        title={t("channel.prio.down")}
        disabled={index === total - 1}
        onclick={() => onMove(index, index + 1)}>▼</button
      >
    </div>

    <span
      class="status-dot"
      class:online={isLive}
      title={isLive ? t("channel.status.online") : t("channel.status.offline")}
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
          title={t("channel.open_tooltip")}
          onclick={() => openUrl(`https://twitch.tv/${channel.login}`)}
        >
          {channel.display_name}
        </button>

        {#if isSubscribed}
          <span class="badge sub-badge" title={subTooltip}>
            {subBadgeLabel}
          </span>
        {/if}
        {#if isLive && isWatching}
          <span class="badge watching-badge" title={t("channel.badge.watching_tip")}>
            {t("channel.badge.watching")}
          </span>
          <span class="badge rate-badge" title={hourlyEstimate.tooltip}>
            {t("channel.rate.pill", { rate: hourlyEstimate.total })}
          </span>
        {/if}
        {#if isLive && runtime?.irc_joined}
          <span class="badge irc-badge" title={t("channel.badge.chat_tip")}>
            {t("channel.badge.chat")}
          </span>
        {/if}
        {#if isLive && runtime?.watch_streak_loan_active}
          <span class="badge streak-badge" title={t("channel.badge.streak_tip")}>
            {t("channel.badge.streak", { cur: runtime.watch_streak_watched_minutes })}
          </span>
        {/if}
        {#if isLive && runtime?.has_active_drops}
          <span class="badge drops-badge">{t("channel.badge.drops")}</span>
        {/if}
      </div>

      {#if isLive}
        <div class="meta">
          <span class="game">{runtime?.game_name ?? t("channel.live.fallback")}</span>
          {#if runtime?.title}
            <span class="sep">•</span>
            <span class="stream-title" title={runtime.title}>{runtime.title}</span>
          {/if}
        </div>
        <div class="submeta">
          {#if runtime?.viewer_count != null}
            <span>{t("channel.meta.viewers", { count: formatNumber(runtime.viewer_count) })}</span>
          {/if}
          {#if activeWatchSecs > 0 || isWatching}
            <span class="timer-pill timer-watch">
              ⏱ {t("channel.timer.watching", { time: formatElapsed(activeWatchSecs) })}
            </span>
          {/if}
          {#if ircPresenceSecs > 0 || runtime?.irc_joined}
            <span class="timer-pill timer-chat">
              💬 {t("channel.timer.chat", { time: formatElapsed(ircPresenceSecs) })}
            </span>
          {/if}
          {#if channel.watch_goal}
            <span>
              • {t("channel.meta.goal", {
                cur: runtime?.watch_goal_accumulated_minutes ?? 0,
                target: channel.watch_goal.target_minutes,
              })}
              {runtime?.watch_goal_completed ? "✓" : ""}
            </span>
          {/if}
        </div>
      {:else}
        <div class="meta offline-text">
          {t("channel.status.offline")}
          {#if channel.watch_goal}
            • {t("channel.meta.goal", {
              cur: runtime?.watch_goal_accumulated_minutes ?? 0,
              target: channel.watch_goal.target_minutes,
            })}
          {/if}
        </div>
      {/if}
    </div>
  </div>

  <div class="right">
    <div class="points-box" title={t("channel.points.tooltip")}>
      <div class="points-val">
        {points !== null ? `${formatNumber(points)} pts` : "— pts"}
      </div>
      {#if sessionGain > 0}
        <div class="points-gain">+{formatNumber(sessionGain)} pts</div>
      {:else}
        <div class="points-sub">
          {isLive ? t("channel.points.live") : t("channel.points.offline")}
        </div>
      {/if}
    </div>

    <div class="controls">
      <button
        class="chip"
        class:chip-on={channel.giveaway_monitor}
        title={t("channel.chip.gw_tip")}
        onclick={toggleGiveawayMonitor}
      >
        GW: {channel.giveaway_monitor ? "ON" : "OFF"}
      </button>

      <button
        class="chip"
        class:chip-on={effectiveAutoSend && channel.giveaway_monitor}
        disabled={!channel.giveaway_monitor}
        title={t("channel.chip.auto_tip")}
        onclick={cycleAutoSend}
      >
        {autoSendLabel()}
      </button>

      <button
        class="chip"
        class:chip-on={channel.watch_goal !== null}
        title={t("channel.chip.goal_tip")}
        onclick={openGoalEditor}
      >
        ⏱
      </button>

      <button
        class="chip"
        class:chip-on={channel.enabled}
        title={channel.enabled ? t("channel.chip.disable_tip") : t("channel.chip.enable_tip")}
        onclick={toggleEnabled}
      >
        {channel.enabled ? t("channel.chip.active") : t("channel.chip.inactive")}
      </button>

      <button class="chip danger" title={t("channel.chip.remove_tip")} onclick={removeSelf}>
        ✕
      </button>
    </div>
  </div>
</div>

{#if editingGoal}
  <div class="goal-editor">
    <label>
      {t("channel.goal.minutes")}
      <input type="number" min="5" max="10000" bind:value={goalMinutes} />
    </label>
    <label>
      {t("channel.goal.action")}
      <select bind:value={goalAction}>
        <option value="notify_and_switch">{t("channel.goal.action_switch")}</option>
        <option value="notify_only">{t("channel.goal.action_notify")}</option>
      </select>
    </label>
    <button class="primary" onclick={saveGoal}>{t("channel.goal.save")}</button>
    {#if channel.watch_goal}
      <button onclick={clearGoal}>{t("channel.goal.clear")}</button>
    {/if}
    <button onclick={() => (editingGoal = false)}>{t("channel.goal.cancel")}</button>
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

  .sub-badge {
    background: rgba(217, 179, 98, 0.14);
    color: #e2c885;
    border: 1px solid rgba(217, 179, 98, 0.42);
  }

  .watching-badge {
    background: rgba(145, 70, 255, 0.25);
    color: #d8b4fe;
    border: 1px solid var(--accent);
  }

  .rate-badge {
    background: rgba(52, 211, 153, 0.12);
    color: #6ee7b7;
    border: 1px solid rgba(52, 211, 153, 0.35);
    font-variant-numeric: tabular-nums;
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
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .timer-pill {
    font-family: Consolas, monospace;
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--bg);
    border: 1px solid var(--border);
  }

  .timer-watch {
    color: #d8b4fe;
    border-color: rgba(145, 70, 255, 0.5);
  }

  .timer-chat {
    color: #7dd3fc;
    border-color: rgba(56, 189, 248, 0.45);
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
