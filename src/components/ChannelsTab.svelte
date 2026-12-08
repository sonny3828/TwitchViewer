<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { bridgeOpenUrl as openUrl } from "../lib/bridge";
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import { getHourlyPointsEstimate, getSubBadgeInfo } from "../lib/points";
  import type {
    ChannelConfig,
    ChannelRuntimeState,
    SlotSelectionMode,
  } from "../lib/types";
  import { t } from "../i18n/index.svelte";
  import ChannelRow from "./ChannelRow.svelte";
  import DropsConflictBanner from "./DropsConflictBanner.svelte";

  let newLogin = $state("");
  let adding = $state(false);
  let refreshing = $state(false);
  let search = $state("");
  let filter = $state<"all" | "online" | "sub" | "watching" | "chat">("all");
  let draggedIndex = $state<number | null>(null);
  let slotBusy = $state(false);
  let nowSec = $state(Math.floor(Date.now() / 1000));
  let clockTimer: number | null = null;

  onMount(() => {
    clockTimer = window.setInterval(() => {
      nowSec = Math.floor(Date.now() / 1000);
    }, 1000);
  });

  onDestroy(() => {
    if (clockTimer !== null) {
      window.clearInterval(clockTimer);
      clockTimer = null;
    }
  });

  const snapshot = $derived(appStore.snapshot);
  const channels = $derived(snapshot?.config.channels ?? []);
  const runtimeMap = $derived(snapshot?.channels_runtime ?? {});
  const slotSelectionMode = $derived<SlotSelectionMode>(
    snapshot?.config.watching.slot_selection_mode ?? "auto",
  );
  const maxSlots = $derived(
    Math.min(2, Math.max(1, snapshot?.config.watching.max_active_watching_slots ?? 2)),
  );
  const autoClaimBonusChests = $derived(
    snapshot?.config.watching.auto_claim_bonus_chests ?? true,
  );

  // Single source of truth strictly from Rust backend (`snapshot.slot_1` & `snapshot.slot_2`)
  const slot1Login = $derived(snapshot?.slot_1?.toLowerCase() ?? null);
  const slot2Login = $derived(snapshot?.slot_2?.toLowerCase() ?? null);
  const selectedDropsChannel = $derived(
    snapshot?.selected_drops_channel?.toLowerCase() ?? null,
  );

  function findChannelByLogin(login: string | null): {
    channel: ChannelConfig;
    runtime: ChannelRuntimeState | undefined;
    isTemporaryAutoFarm: boolean;
  } | null {
    if (!login) return null;
    const ch = channels.find((c) => c.login.toLowerCase() === login);
    if (ch) {
      return {
        channel: ch,
        runtime: runtimeMap[ch.channel_id],
        isTemporaryAutoFarm: false,
      };
    }
    const af = snapshot?.drops_auto_farm;
    if (
      af?.campaign_id &&
      af.channel_login &&
      af.channel_id &&
      af.channel_login.toLowerCase() === login
    ) {
      const tempChannel: ChannelConfig = {
        login: af.channel_login,
        channel_id: af.channel_id,
        display_name: af.channel_display_name ?? af.channel_login,
        avatar_url: null,
        priority: 0,
        enabled: true,
        giveaway_monitor: false,
        giveaway_auto_send: false,
        watch_goal: null,
      };
      return {
        channel: tempChannel,
        runtime: runtimeMap[af.channel_id],
        isTemporaryAutoFarm: true,
      };
    }
    return null;
  }

  async function stopTemporaryAutoFarm() {
    if (slotBusy) return;
    slotBusy = true;
    try {
      await api.stopCampaignAutoFarm();
      await appStore.refresh();
      appStore.notify(t("drops.autofarm.toast_stopped"));
    } catch (err) {
      appStore.setError(err);
    } finally {
      slotBusy = false;
    }
  }

  const slot1Info = $derived(findChannelByLogin(slot1Login));
  const slot2Info = $derived(findChannelByLogin(slot2Login));
  const bothSlotsHaveDrops = $derived(
    Boolean(
      slot1Info?.runtime?.has_active_drops &&
        slot2Info?.runtime?.has_active_drops,
    ),
  );
  const activeSlotCount = $derived(
    (slot1Login ? 1 : 0) + (slot2Login ? 1 : 0),
  );

  const liveActiveChannels = $derived.by(() =>
    channels.filter((ch) => ch.enabled && Boolean(runtimeMap[ch.channel_id]?.is_live)),
  );

  const filteredChannels = $derived.by(() => {
    const q = search.trim().toLowerCase();
    return channels.filter((ch) => {
      const rt = runtimeMap[ch.channel_id];
      const chLogin = ch.login.toLowerCase();
      const inActiveSlot = chLogin === slot1Login || chLogin === slot2Login;
      if (filter === "online" && !rt?.is_live) return false;
      if (filter === "sub" && !rt?.is_subscribed) return false;
      if (filter === "watching" && !inActiveSlot) return false;
      if (filter === "chat" && !rt?.irc_joined) return false;
      if (q) {
        const hay = `${ch.login} ${ch.display_name} ${rt?.game_name ?? ""} ${rt?.title ?? ""}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  });

  const onlineCount = $derived(
    channels.filter((c) => runtimeMap[c.channel_id]?.is_live).length,
  );
  const subCount = $derived(
    channels.filter((c) => runtimeMap[c.channel_id]?.is_subscribed).length,
  );
  const ircChatsCount = $derived(
    channels.filter((c) => runtimeMap[c.channel_id]?.irc_joined).length,
  );

  function slotNumberFor(login: string): 1 | 2 | null {
    const lower = login.toLowerCase();
    if (slot1Login === lower) return 1;
    if (slot2Login === lower) return 2;
    return null;
  }

  async function setSelectionMode(mode: SlotSelectionMode) {
    if (mode === slotSelectionMode || slotBusy) return;
    slotBusy = true;
    try {
      await api.setSlotSelectionMode(mode);
      appStore.notify(
        mode === "auto"
          ? t("slots.toast.mode_auto")
          : t("slots.toast.mode_manual"),
      );
    } catch (err) {
      appStore.setError(err);
    } finally {
      slotBusy = false;
    }
  }

  async function assignSlot(slot: 1 | 2, login: string | null, displayName?: string) {
    if (slotBusy) return;
    slotBusy = true;
    try {
      await api.assignWatchingSlot(slot, login);
      if (login) {
        appStore.notify(
          t("slots.toast.assigned", { name: displayName ?? login, slot }),
        );
      } else {
        appStore.notify(t("slots.toast.released", { slot }));
      }
    } catch (err) {
      appStore.setError(err);
    } finally {
      slotBusy = false;
    }
  }

  async function switchDropsFocus(login: string, displayName: string) {
    if (slotBusy) return;
    slotBusy = true;
    try {
      await api.selectDropsFocusChannel(login);
      appStore.notify(t("drops.conflict.toast_chosen", { name: displayName }));
    } catch (err) {
      appStore.setError(err);
    } finally {
      slotBusy = false;
    }
  }

  async function handleAdd(e: SubmitEvent) {
    e.preventDefault();
    const login = newLogin.trim();
    if (!login) return;
    adding = true;
    try {
      const added = await api.addChannel(login);
      newLogin = "";
      appStore.notify(t("channels.toast.added", { name: added.display_name }));
    } catch (err) {
      appStore.setError(err);
    } finally {
      adding = false;
    }
  }

  async function handleRefresh() {
    refreshing = true;
    try {
      const n = await api.refreshAllChannelsNow();
      appStore.notify(t("channels.toast.refreshed", { count: n }));
    } catch (err) {
      appStore.setError(err);
    } finally {
      refreshing = false;
    }
  }

  async function moveChannel(from: number, to: number) {
    if (to < 0 || to >= channels.length || from === to) return;
    const ids = channels.map((c) => c.channel_id);
    const [moved] = ids.splice(from, 1);
    ids.splice(to, 0, moved);
    try {
      await api.reorderChannels(ids);
    } catch (err) {
      appStore.setError(err);
    }
  }

  function handleDragStart(idx: number) {
    draggedIndex = idx;
  }

  function handleDragOver(e: DragEvent, _idx: number) {
    e.preventDefault();
  }

  async function handleDrop(targetIdx: number) {
    if (draggedIndex !== null && draggedIndex !== targetIdx) {
      await moveChannel(draggedIndex, targetIdx);
    }
    draggedIndex = null;
  }
</script>

<section class="channels-tab">
  {#if snapshot?.auth.authenticated}
    <DropsConflictBanner />

    <div class="slots-banner">
      <div class="slots-header">
        <div class="slots-title">
          <span class="slots-dot" class:live={activeSlotCount > 0}></span>
          <strong>
            {t("slots.banner.title", { used: activeSlotCount, max: maxSlots })}
          </strong>
        </div>

        <div class="mode-switch" role="group">
          <button
            class="mode-btn"
            class:selected={slotSelectionMode === "auto"}
            disabled={slotBusy}
            title={t("slots.mode.auto_tip")}
            onclick={() => setSelectionMode("auto")}
          >
            {t("slots.mode.auto")}
          </button>
          <button
            class="mode-btn"
            class:selected={slotSelectionMode === "manual"}
            disabled={slotBusy}
            title={t("slots.mode.manual_tip")}
            onclick={() => setSelectionMode("manual")}
          >
            {t("slots.mode.manual")}
          </button>
        </div>
      </div>

      <div class="slots-grid">
        {#each [1, 2] as slotNum (slotNum)}
          {@const slot = slotNum as 1 | 2}
          {@const info = slot === 1 ? slot1Info : slot2Info}
          {@const currentLogin = slot === 1 ? slot1Login : slot2Login}
          {@const slotDisabledByCap = slot === 2 && maxSlots < 2}
          {@const subInfo = getSubBadgeInfo(info?.runtime)}
          {@const estimate = getHourlyPointsEstimate(info?.runtime, autoClaimBonusChests)}
          {@const slotHasDrops = Boolean(info?.runtime?.has_active_drops)}
          {@const isDropsFocused =
            slotHasDrops &&
            (!bothSlotsHaveDrops || selectedDropsChannel === currentLogin)}
          {@const isDropsPaused =
            slotHasDrops && bothSlotsHaveDrops && selectedDropsChannel !== currentLogin}
          {@const dropsCampaignLabel =
            info?.runtime?.active_drop_campaign_name?.trim() ||
            info?.runtime?.game_name?.trim() ||
            t("drops.fallback_game")}

          <div
            class="slot-card"
            class:occupied={Boolean(info)}
            class:slot-dim={slotDisabledByCap}
          >
            <div class="slot-card-top">
              <div class="slot-top-badges">
                <span class="slot-pill" class:slot2={slot === 2}>
                  {slot === 1 ? t("slots.card.slot1") : t("slots.card.slot2")}
                </span>
                {#if info?.isTemporaryAutoFarm}
                  <span class="slot-autofarm-pill">
                    {t("slots.badge.autofarm_temp")}
                  </span>
                {/if}
                {#if info && isDropsFocused}
                  <span
                    class="slot-drops-pill active"
                    title={t("drops.slot.active_tip", { campaign: dropsCampaignLabel })}
                  >
                    {t("drops.slot.active")}
                  </span>
                {:else if info && isDropsPaused}
                  <span
                    class="slot-drops-pill paused"
                    title={t("drops.slot.paused_tip", { campaign: dropsCampaignLabel })}
                  >
                    {t("drops.slot.paused")}
                  </span>
                {/if}
              </div>

              <div class="slot-top-actions">
                {#if info && isDropsPaused}
                  <button
                    class="slot-switch-drops-btn"
                    disabled={slotBusy}
                    title={t("drops.slot.switch_here_tip", { name: info.channel.display_name })}
                    onclick={() => switchDropsFocus(info.channel.login, info.channel.display_name)}
                  >
                    {t("drops.slot.switch_here")}
                  </button>
                {/if}
                {#if info?.isTemporaryAutoFarm}
                  <button
                    class="slot-release-btn"
                    disabled={slotBusy}
                    title={t("drops.autofarm.btn_stop_tip")}
                    onclick={stopTemporaryAutoFarm}
                  >
                    ■ {t("drops.autofarm.btn_stop")}
                  </button>
                {:else if info}
                  <button
                    class="slot-release-btn"
                    disabled={slotBusy}
                    title={t("slots.btn.release_tip")}
                    onclick={() => assignSlot(slot, null)}
                  >
                    × {t("slots.btn.release")}
                  </button>
                {/if}
              </div>
            </div>

            {#if slotDisabledByCap}
              <div class="slot-empty">{t("slots.card.disabled_cap")}</div>
            {:else}
              {#if info}
                <div class="slot-body">
                  {#if info.channel.avatar_url}
                    <img
                      class="slot-avatar"
                      src={info.channel.avatar_url}
                      alt={info.channel.display_name}
                    />
                  {:else}
                    <div class="slot-avatar placeholder">
                      {info.channel.display_name.slice(0, 2).toUpperCase()}
                    </div>
                  {/if}
                  <div class="slot-meta">
                    <div class="slot-name-row">
                      <button
                        class="slot-name-link"
                        title={t("channel.open_tooltip")}
                        onclick={() => openUrl(`https://twitch.tv/${info.channel.login}`)}
                      >
                        {info.channel.display_name}
                      </button>
                      {#if subInfo.isSubscribed}
                        <span class="mini-badge sub-badge" title={subInfo.tooltip}>
                          {subInfo.label}
                        </span>
                      {/if}
                      <span class="mini-badge rate-badge" title={estimate.tooltip}>
                        {t("channel.rate.pill", { rate: estimate.total })}
                      </span>
                    </div>
                    <div class="slot-game">
                      {info.runtime?.game_name ?? t("channel.live.fallback")}
                    </div>
                  </div>
                </div>
              {:else if slotSelectionMode === "auto"}
                <div class="slot-empty">{t("slots.card.free")}</div>
              {/if}

              <!-- Direct quick selector dropdown inside every slot card -->
              <div class="slot-picker">
                {#if info?.isTemporaryAutoFarm}
                  <span class="picker-none">
                    {t("slots.autofarm.picker_hint", {
                      campaign:
                        snapshot?.drops_auto_farm.campaign_name ??
                        dropsCampaignLabel,
                    })}
                  </span>
                {:else if liveActiveChannels.length === 0}
                  <span class="picker-none">{t("slots.card.no_live")}</span>
                {:else}
                  <select
                    disabled={slotBusy}
                    value={currentLogin ?? ""}
                    onchange={(e) => {
                      const chosen = (e.currentTarget as HTMLSelectElement).value;
                      if (!chosen) {
                        assignSlot(slot, null);
                        return;
                      }
                      const match = channels.find((c) => c.login.toLowerCase() === chosen);
                      assignSlot(slot, chosen, match?.display_name);
                    }}
                  >
                    <option value="">{t("slots.card.select_ph")}</option>
                    {#each liveActiveChannels as cand (cand.channel_id)}
                      {@const candRt = runtimeMap[cand.channel_id]}
                      <option value={cand.login.toLowerCase()}>
                        {cand.display_name}
                        {candRt?.game_name ? ` — ${candRt.game_name}` : ""}
                      </option>
                    {/each}
                  </select>
                {/if}
              </div>
            {/if}
          </div>
        {/each}
      </div>
    </div>
  {/if}

  <div class="toolbar">
    <form class="add-form" onsubmit={handleAdd}>
      <input
        type="text"
        placeholder={t("channels.add.placeholder")}
        bind:value={newLogin}
        disabled={!snapshot?.auth.authenticated || adding}
      />
      <button
        class="primary"
        type="submit"
        disabled={!snapshot?.auth.authenticated || adding || !newLogin.trim()}
      >
        {adding ? t("channels.add.busy") : t("channels.add.btn")}
      </button>
    </form>

    <div class="filters">
      <input
        type="text"
        class="search"
        placeholder={t("channels.search.placeholder")}
        bind:value={search}
      />
      <button class:active={filter === "all"} onclick={() => (filter = "all")}>
        {t("channels.filter.all", { count: channels.length })}
      </button>
      <button
        class:active={filter === "online"}
        onclick={() => (filter = "online")}
      >
        {t("channels.filter.online", { count: onlineCount })}
      </button>
      <button
        class:active={filter === "sub"}
        onclick={() => (filter = "sub")}
      >
        {t("channels.filter.sub", { count: subCount })}
      </button>
      <button
        class:active={filter === "watching"}
        onclick={() => (filter = "watching")}
      >
        {t("channels.filter.watching", { count: activeSlotCount })}
      </button>
      <button
        class:active={filter === "chat"}
        onclick={() => (filter = "chat")}
      >
        {t("channels.filter.chat", { count: ircChatsCount })}
      </button>
      <button
        disabled={!snapshot?.auth.authenticated || refreshing}
        onclick={handleRefresh}
      >
        {refreshing ? t("channels.refresh.busy") : `↻ ${t("channels.refresh.btn")}`}
      </button>
    </div>
  </div>

  {#if !snapshot?.auth.authenticated}
    <div class="empty-state">{t("channels.empty.unauth")}</div>
  {:else if channels.length === 0}
    <div class="empty-state">{t("channels.empty.none")}</div>
  {:else if filteredChannels.length === 0}
    <div class="empty-state">{t("channels.empty.filtered")}</div>
  {:else}
    <div class="list" role="list">
      {#each filteredChannels as ch (ch.channel_id)}
        {@const realIdx = channels.findIndex((c) => c.channel_id === ch.channel_id)}
        <ChannelRow
          channel={ch}
          runtime={runtimeMap[ch.channel_id]}
          slotNumber={slotNumberFor(ch.login)}
          {maxSlots}
          globalAutoSend={snapshot.config.giveaways.auto_send_global}
          {autoClaimBonusChests}
          {nowSec}
          index={realIdx}
          total={channels.length}
          onMove={moveChannel}
          onAssignSlot={assignSlot}
          onDragStart={handleDragStart}
          onDragOver={handleDragOver}
          onDrop={handleDrop}
        />
      {/each}
    </div>
  {/if}
</section>

<style>
  .channels-tab {
    display: flex;
    flex-direction: column;
    gap: 10px;
    height: 100%;
    min-height: 0;
  }

  .slots-banner {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .slots-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }

  .slots-title {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 13px;
  }

  .slots-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--text-muted);
  }

  .slots-dot.live {
    background: var(--accent);
    box-shadow: 0 0 0 3px rgba(145, 70, 255, 0.22);
  }

  .mode-switch {
    display: inline-flex;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 2px;
    gap: 2px;
  }

  .mode-btn {
    font-size: 11px;
    padding: 3px 9px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-muted);
  }

  .mode-btn.selected {
    background: rgba(145, 70, 255, 0.24);
    color: #fff;
    font-weight: 600;
  }

  .slots-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
  }

  @media (max-width: 720px) {
    .slots-grid {
      grid-template-columns: 1fr;
    }
  }

  .slot-card {
    background: var(--bg);
    border: 1px dashed var(--border);
    border-radius: 7px;
    padding: 8px 10px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .slot-card.occupied {
    border-style: solid;
    border-color: rgba(145, 70, 255, 0.55);
  }

  .slot-card.slot-dim {
    opacity: 0.5;
  }

  .slot-card-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    flex-wrap: wrap;
  }

  .slot-top-badges,
  .slot-top-actions {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
  }

  .slot-drops-pill {
    font-size: 9.5px;
    font-weight: 700;
    padding: 1px 6px;
    border-radius: 4px;
    letter-spacing: 0.3px;
    text-transform: uppercase;
  }

  .slot-autofarm-pill {
    font-size: 9.5px;
    font-weight: 700;
    padding: 1px 6px;
    border-radius: 4px;
    letter-spacing: 0.3px;
    text-transform: uppercase;
    background: rgba(145, 70, 255, 0.22);
    color: #e9d5ff;
    border: 1px solid rgba(145, 70, 255, 0.55);
  }

  .slot-drops-pill.active {
    background: rgba(34, 197, 94, 0.18);
    color: #86efac;
    border: 1px solid rgba(34, 197, 94, 0.55);
  }

  .slot-drops-pill.paused {
    background: rgba(245, 158, 11, 0.16);
    color: #fde68a;
    border: 1px solid rgba(245, 158, 11, 0.5);
  }

  .slot-switch-drops-btn {
    font-size: 10px;
    font-weight: 600;
    padding: 2px 7px;
    border-radius: 4px;
    background: rgba(145, 70, 255, 0.18);
    border: 1px solid rgba(145, 70, 255, 0.5);
    color: #e9d5ff;
  }

  .slot-switch-drops-btn:hover:not(:disabled) {
    background: rgba(145, 70, 255, 0.32);
    border-color: #a970ff;
  }

  .slot-pill {
    font-size: 10px;
    font-weight: 700;
    padding: 1px 6px;
    border-radius: 4px;
    letter-spacing: 0.4px;
    background: rgba(145, 70, 255, 0.22);
    color: #d8b4fe;
    border: 1px solid rgba(145, 70, 255, 0.55);
  }

  .slot-pill.slot2 {
    background: rgba(99, 102, 241, 0.22);
    color: #c7d2fe;
    border-color: rgba(99, 102, 241, 0.55);
  }

  .slot-release-btn {
    font-size: 10px;
    padding: 2px 7px;
    border-radius: 4px;
    color: var(--text-muted);
  }

  .slot-release-btn:hover {
    color: #fca5a5;
    border-color: var(--red);
  }

  .slot-body {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .slot-avatar {
    width: 30px;
    height: 30px;
    border-radius: 50%;
    object-fit: cover;
    flex-shrink: 0;
    background: var(--surface-2);
  }

  .slot-avatar.placeholder {
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 11px;
    font-weight: 700;
    color: var(--text-muted);
  }

  .slot-meta {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .slot-name-row {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
  }

  .slot-name-link {
    background: none;
    border: none;
    padding: 0;
    color: var(--text);
    font-weight: 700;
    font-size: 13px;
  }

  .slot-name-link:hover {
    color: var(--accent-hover);
    text-decoration: underline;
  }

  .slot-game {
    font-size: 11px;
    color: #c4b5fd;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .slot-empty {
    font-size: 12px;
    color: var(--text-muted);
    padding: 2px 0;
  }

  .slot-picker select {
    width: 100%;
    font-size: 11px;
    background: var(--surface);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 5px;
    padding: 4px 6px;
  }

  .picker-none {
    font-size: 11px;
    color: var(--text-muted);
  }

  .mini-badge {
    font-size: 9px;
    font-weight: 700;
    padding: 1px 5px;
    border-radius: 4px;
    letter-spacing: 0.3px;
  }

  .mini-badge.sub-badge {
    background: rgba(217, 179, 98, 0.14);
    color: #e2c885;
    border: 1px solid rgba(217, 179, 98, 0.42);
  }

  .mini-badge.rate-badge {
    background: rgba(52, 211, 153, 0.12);
    color: #6ee7b7;
    border: 1px solid rgba(52, 211, 153, 0.35);
    font-variant-numeric: tabular-nums;
  }

  .toolbar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }

  .add-form {
    display: flex;
    gap: 6px;
    flex: 1 1 260px;
    max-width: 380px;
  }

  .add-form input {
    flex: 1;
  }

  .filters {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .search {
    width: 150px;
  }

  .filters button.active {
    border-color: var(--accent);
    background: rgba(145, 70, 255, 0.18);
    color: #fff;
  }

  .list {
    display: flex;
    flex-direction: column;
    gap: 8px;
    overflow-y: auto;
    padding-right: 4px;
    flex: 1;
  }

  .empty-state {
    background: var(--surface);
    border: 1px dashed var(--border);
    border-radius: 8px;
    padding: 28px;
    text-align: center;
    color: var(--text-muted);
  }
</style>
