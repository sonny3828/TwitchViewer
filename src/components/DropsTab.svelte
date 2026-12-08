<script lang="ts">
  import { bridgeOpenUrl as openUrl } from "../lib/bridge";
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import { i18n, t } from "../i18n/index.svelte";
  import type { DropCampaignType, DropProgressItem } from "../lib/types";
  import DropsConflictBanner from "./DropsConflictBanner.svelte";

  type CampaignFilter =
    | "farmable"
    | "all"
    | "in_progress"
    | "linked"
    | "completed";

  interface GroupedDropCampaign {
    id: string;
    name: string;
    gameId: string | null;
    gameName: string;
    hasExternalGame: boolean;
    imageUrl: string | null;
    description: string | null;
    startAt: string | null;
    endAt: string | null;
    isAccountConnected: boolean;
    requiresAccountLink: boolean;
    accountLinkUrl: string | null;
    detailsUrl: string | null;
    campaignType: DropCampaignType;
    isFarmable: boolean;
    requiredSubs: number | null;
    allowIsEnabled: boolean;
    allowedChannelIds: string[];
    items: DropProgressItem[];
    claimedCount: number;
    readyToClaimCount: number;
    totalCount: number;
    isCompleted: boolean;
    hasProgress: boolean;
    isFarming: boolean;
    isAutoFarmTarget: boolean;
    isAutoFarmWaiting: boolean;
    farmingChannels: string[];
    eligibleMonitoredChannels: string[];
    activeTier: DropProgressItem | null;
    overallPercent: number;
  }

  let refreshing = $state(false);
  let claimingId = $state<string | null>(null);
  let farmingBusyId = $state<string | null>(null);
  let stoppingAutoFarm = $state(false);
  // Default to "farmable" so sub-gift / non-farmable campaigns are hidden at a glance
  let filter = $state<CampaignFilter>("farmable");
  let searchQuery = $state("");
  // Strictly collapsed by default (`false` for every campaign until manually clicked)
  let expandedMap = $state<Record<string, boolean>>({});

  const snapshot = $derived(appStore.snapshot);
  const drops = $derived(snapshot?.drops ?? []);
  const activeCampaigns = $derived(snapshot?.active_campaigns ?? []);
  const history = $derived(snapshot?.claimed_drops_history ?? []);
  const autoFarm = $derived(snapshot?.drops_auto_farm ?? null);

  const watchedWithoutDrops = $derived.by(() => {
    if (!snapshot) return [] as { name: string; game: string | null }[];
    const slots = [snapshot.slot_1, snapshot.slot_2]
      .filter((s): s is string => Boolean(s))
      .map((s) => s.toLowerCase());
    const out: { name: string; game: string | null }[] = [];
    for (const login of slots) {
      const ch = snapshot.config.channels.find(
        (c) => c.login.toLowerCase() === login,
      );
      if (!ch) continue;
      const rt = snapshot.channels_runtime[ch.channel_id];
      if (rt?.is_live && !rt.has_active_drops) {
        out.push({
          name: ch.display_name,
          game: rt.game_name?.trim() || null,
        });
      }
    }
    return out;
  });

  const campaigns = $derived.by<GroupedDropCampaign[]>(() => {
    if (drops.length === 0 && activeCampaigns.length === 0) return [];

    const byKey = new Map<string, DropProgressItem[]>();
    for (const item of drops) {
      const key =
        item.campaign_id?.trim() ||
        item.campaign_name?.trim() ||
        item.drop_id ||
        item.benefit_name;
      const bucket = byKey.get(key);
      if (bucket) {
        bucket.push(item);
      } else {
        byKey.set(key, [item]);
      }
    }

    const activeCampById = new Map(
      activeCampaigns.filter((c) => c.id).map((c) => [c.id, c]),
    );
    // Guarantee every ACTIVE campaign from ViewerDropsDashboard appears even if it has 0 timeBasedDrops yet
    for (const camp of activeCampaigns) {
      const key = camp.id?.trim() || camp.name?.trim();
      if (key && !byKey.has(key)) {
        byKey.set(key, []);
      }
    }

    const activeSlotLogins = new Set(
      [snapshot?.slot_1, snapshot?.slot_2]
        .filter((s): s is string => Boolean(s))
        .map((s) => s.toLowerCase()),
    );
    const configuredChannels = snapshot?.config.channels ?? [];
    const runtimeMap = snapshot?.channels_runtime ?? {};

    const grouped: GroupedDropCampaign[] = [];

    for (const [id, rawItems] of byKey.entries()) {
      // Sort reward tiers ascending by required watch time (e.g. 10 min -> 30 min -> 60 min)
      const items = [...rawItems].sort((a, b) => {
        if (a.required_minutes !== b.required_minutes) {
          return a.required_minutes - b.required_minutes;
        }
        return a.benefit_name.localeCompare(b.benefit_name);
      });

      const first = items[0];
      const meta = activeCampById.get(id);
      const gameId =
        items.find((i) => i.game_id)?.game_id ?? meta?.game_id ?? null;
      const rawGameName =
        items.find((i) => i.game_name?.trim())?.game_name?.trim() ??
        meta?.game_name?.trim() ??
        null;
      const hasExternalGame = Boolean(gameId || rawGameName);
      const gameName = rawGameName || t("drops.fallback_game");
      const name =
        items.find((i) => i.campaign_name?.trim())?.campaign_name?.trim() ||
        meta?.name?.trim() ||
        gameName;
      const imageUrl =
        items.find((i) => i.campaign_image_url)?.campaign_image_url ??
        meta?.image_url ??
        items.find((i) => i.image_url)?.image_url ??
        null;
      const description =
        items
          .find((i) => i.campaign_description?.trim())
          ?.campaign_description?.trim() ??
        meta?.description?.trim() ??
        null;

      let startAt: string | null = meta?.start_at ?? null;
      let endAt: string | null = meta?.end_at ?? null;
      let isAccountConnected = Boolean(meta?.is_account_connected);
      let requiresAccountLink = Boolean(meta?.requires_account_link);
      let accountLinkUrl: string | null = meta?.account_link_url ?? null;
      let detailsUrl: string | null = meta?.details_url ?? null;
      let requiredSubs: number | null =
        meta?.required_subs && meta.required_subs > 0
          ? meta.required_subs
          : null;
      let allowIsEnabled = Boolean(meta?.allow_is_enabled);
      const allowedSet = new Set<string>(meta?.allowed_channel_ids ?? []);

      for (const it of items) {
        if (it.start_at && (!startAt || it.start_at < startAt)) {
          startAt = it.start_at;
        }
        if (it.end_at && (!endAt || it.end_at > endAt)) {
          endAt = it.end_at;
        }
        if (it.account_link_url && !accountLinkUrl) {
          accountLinkUrl = it.account_link_url;
        }
        if (it.details_url && !detailsUrl) {
          detailsUrl = it.details_url;
        }
        if (it.required_subs && it.required_subs > 0) {
          requiredSubs =
            requiredSubs === null
              ? it.required_subs
              : Math.min(requiredSubs, it.required_subs);
        }
        if (it.is_account_connected) {
          isAccountConnected = true;
        }
        if (it.requires_account_link) {
          requiresAccountLink = true;
        }
        if (it.allow_is_enabled) {
          allowIsEnabled = true;
        }
        for (const chId of it.allowed_channel_ids ?? []) {
          if (chId) allowedSet.add(chId);
        }
      }
      if (isAccountConnected) {
        requiresAccountLink = false;
      }

      // Strictly classify farmable watch-time campaigns vs sub-gift / non-farmable campaigns
      const hasFarmableItem = items.some(
        (it) =>
          it.is_farmable !== false &&
          it.required_minutes > 0 &&
          !(it.required_subs && it.required_subs > 0),
      );
      const hasSubGiftItem = items.some(
        (it) =>
          it.campaign_type === "sub_gift" ||
          (it.required_subs !== undefined &&
            it.required_subs !== null &&
            it.required_subs > 0),
      );

      let campaignType: DropCampaignType;
      let isFarmable: boolean;
      if (hasFarmableItem) {
        campaignType = "watch";
        isFarmable = true;
      } else if (meta?.is_farmable === false) {
        campaignType = meta.campaign_type ?? (hasSubGiftItem ? "sub_gift" : "other");
        isFarmable = false;
      } else if (items.length > 0) {
        campaignType =
          hasSubGiftItem || meta?.campaign_type === "sub_gift"
            ? "sub_gift"
            : "other";
        isFarmable = false;
      } else {
        campaignType = meta?.campaign_type ?? "watch";
        isFarmable = meta?.is_farmable ?? true;
      }
      const allowedChannelIds = [...allowedSet];

      const claimedCount = items.filter((i) => i.is_claimed).length;
      const readyToClaimCount = items.filter(
        (i) =>
          !i.is_claimed &&
          i.required_minutes > 0 &&
          i.current_minutes >= i.required_minutes,
      ).length;
      const totalCount = items.length;
      const isCompleted =
        Boolean(meta?.is_completed) || (totalCount > 0 && claimedCount === totalCount);
      const hasProgress =
        claimedCount > 0 || items.some((i) => i.current_minutes > 0);
      const activeTier = items.find((i) => !i.is_claimed) ?? null;

      const isAutoFarmTarget = Boolean(
        autoFarm?.campaign_id && autoFarm.campaign_id === id,
      );
      const isAutoFarmWaiting = Boolean(
        isAutoFarmTarget && autoFarm?.waiting_for_live,
      );

      // Match actively watched channels farming this campaign (including temporary Auto-Farm channel)
      const farmingChannels: string[] = [];
      const eligibleMonitoredChannels: string[] = [];

      if (isAutoFarmTarget && !isAutoFarmWaiting && autoFarm?.channel_display_name) {
        farmingChannels.push(autoFarm.channel_display_name);
      }

      const campIdRef = first?.campaign_id || meta?.id || id;
      const campNameRef = first?.campaign_name || meta?.name || name;

      for (const ch of configuredChannels) {
        const rt = runtimeMap[ch.channel_id];
        const isWatchedSlot = activeSlotLogins.has(ch.login.toLowerCase());
        const matchesCampaign =
          (rt?.active_drop_campaign_id &&
            campIdRef &&
            rt.active_drop_campaign_id === campIdRef) ||
          (rt?.active_drop_campaign_name &&
            campNameRef &&
            rt.active_drop_campaign_name.toLowerCase() ===
              campNameRef.toLowerCase());

        if (isWatchedSlot && rt?.is_live && rt.has_active_drops && matchesCampaign) {
          if (
            !farmingChannels.some(
              (n) => n.toLowerCase() === ch.display_name.toLowerCase(),
            )
          ) {
            farmingChannels.push(ch.display_name);
          }
        }
        if (allowedSet.size > 0 && allowedSet.has(ch.channel_id)) {
          eligibleMonitoredChannels.push(ch.display_name);
        }
      }

      const isFarming =
        isFarmable &&
        (farmingChannels.length > 0 || (isAutoFarmTarget && !isAutoFarmWaiting)) &&
        !isCompleted;

      // Global progress percentage across campaign tiers
      let overallPercent = 0;
      if (isCompleted) {
        overallPercent = 100;
      } else {
        const totalReq = items.reduce(
          (acc, i) => acc + Math.max(0, i.required_minutes),
          0,
        );
        if (totalReq > 0) {
          const totalDone = items.reduce((acc, i) => {
            if (i.is_claimed) return acc + Math.max(0, i.required_minutes);
            return acc + Math.min(i.current_minutes, i.required_minutes);
          }, 0);
          overallPercent = Math.min(100, Math.round((totalDone / totalReq) * 100));
        } else if (totalCount > 0) {
          overallPercent = Math.round((claimedCount / totalCount) * 100);
        }
      }

      grouped.push({
        id,
        name,
        gameId,
        gameName,
        hasExternalGame,
        imageUrl,
        description,
        startAt,
        endAt,
        isAccountConnected,
        requiresAccountLink,
        accountLinkUrl,
        detailsUrl,
        campaignType,
        isFarmable,
        requiredSubs,
        allowIsEnabled,
        allowedChannelIds,
        items,
        claimedCount,
        readyToClaimCount,
        totalCount,
        isCompleted,
        hasProgress,
        isFarming,
        isAutoFarmTarget,
        isAutoFarmWaiting,
        farmingChannels,
        eligibleMonitoredChannels,
        activeTier,
        overallPercent,
      });
    }

    // Order: active Auto-Farm -> farming -> ready to claim -> in progress -> farmable -> completed -> non-farmable
    grouped.sort((a, b) => {
      const rank = (c: GroupedDropCampaign): number => {
        if (!c.isFarmable) return 7;
        if (c.isAutoFarmTarget) return 0;
        if (c.isFarming) return 1;
        if (c.readyToClaimCount > 0) return 2;
        if (c.hasProgress && !c.isCompleted) return 3;
        if (!c.isCompleted && !c.requiresAccountLink) return 4;
        if (!c.isCompleted) return 5;
        return 6;
      };
      const diff = rank(a) - rank(b);
      if (diff !== 0) return diff;
      return a.name.localeCompare(b.name);
    });

    return grouped;
  });

  const filterCounts = $derived.by(() => {
    let farmable = 0;
    let inProgress = 0;
    let linked = 0;
    let completed = 0;
    for (const c of campaigns) {
      if (c.isCompleted) {
        completed++;
      } else {
        if (c.isFarmable) {
          farmable++;
        }
        if (
          c.isFarmable &&
          (c.isAutoFarmTarget ||
            c.isFarming ||
            c.hasProgress ||
            c.readyToClaimCount > 0)
        ) {
          inProgress++;
        }
        if (c.isFarmable && !c.requiresAccountLink) {
          linked++;
        }
      }
    }
    return {
      farmable,
      all: campaigns.length,
      inProgress,
      linked,
      completed,
    };
  });

  const filteredCampaigns = $derived.by(() => {
    const q = searchQuery.trim().toLowerCase();
    return campaigns.filter((c) => {
      if (filter === "farmable") {
        if (!c.isFarmable || c.isCompleted) return false;
      } else if (filter === "in_progress") {
        if (
          !c.isFarmable ||
          c.isCompleted ||
          !(
            c.isAutoFarmTarget ||
            c.isFarming ||
            c.hasProgress ||
            c.readyToClaimCount > 0
          )
        ) {
          return false;
        }
      } else if (filter === "linked") {
        if (!c.isFarmable || c.isCompleted || c.requiresAccountLink) return false;
      } else if (filter === "completed") {
        if (!c.isCompleted) return false;
      }

      if (!q) return true;
      if (c.name.toLowerCase().includes(q)) return true;
      if (c.gameName.toLowerCase().includes(q)) return true;
      if (c.description && c.description.toLowerCase().includes(q)) return true;
      return c.items.some((it) => it.benefit_name.toLowerCase().includes(q));
    });
  });

  function isCampaignExpanded(id: string): boolean {
    return Boolean(expandedMap[id]);
  }

  function toggleCampaign(id: string) {
    expandedMap = {
      ...expandedMap,
      [id]: !expandedMap[id],
    };
  }

  function handleHeaderKeydown(e: KeyboardEvent, id: string) {
    if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      toggleCampaign(id);
    }
  }

  async function refreshDrops() {
    refreshing = true;
    try {
      const n = await api.refreshDropsNow();
      await appStore.refresh();
      appStore.notify(t("drops.toast.synced", { count: n }));
    } catch (e) {
      appStore.setError(e);
    } finally {
      refreshing = false;
    }
  }

  async function claimDrop(dropInstanceId: string) {
    claimingId = dropInstanceId;
    try {
      const ok = await api.claimDropNow(dropInstanceId);
      if (ok) {
        appStore.notify(t("drops.toast.claimed"));
      }
    } catch (e) {
      appStore.setError(e);
    } finally {
      claimingId = null;
    }
  }

  async function startFarm(campaign: GroupedDropCampaign, e: MouseEvent) {
    e.stopPropagation();
    farmingBusyId = campaign.id;
    try {
      const res = await api.startCampaignAutoFarm(campaign.id);
      if (res.waiting_for_live || !res.channel_display_name) {
        appStore.notify(
          t("drops.autofarm.toast_waiting", { campaign: campaign.name }),
        );
      } else {
        appStore.notify(
          t("drops.autofarm.toast_started", {
            channel: res.channel_display_name,
            campaign: campaign.name,
          }),
        );
      }
    } catch (err) {
      appStore.setError(err);
    } finally {
      farmingBusyId = null;
    }
  }

  async function stopFarm(e?: MouseEvent) {
    e?.stopPropagation();
    stoppingAutoFarm = true;
    try {
      await api.stopCampaignAutoFarm();
      appStore.notify(t("drops.autofarm.toast_stopped"));
    } catch (err) {
      appStore.setError(err);
    } finally {
      stoppingAutoFarm = false;
    }
  }

  function pct(cur: number, req: number): number {
    if (req <= 0) return 0;
    return Math.min(100, Math.round((cur / req) * 100));
  }

  function formatSubBadge(requiredSubs: number | null | undefined): string {
    if (requiredSubs && requiredSubs > 0) {
      return requiredSubs === 1
        ? t("drops.badge.sub_gift_one", { count: requiredSubs })
        : t("drops.badge.sub_gift_other", { count: requiredSubs });
    }
    return t("drops.badge.sub_required");
  }

  function formatNonFarmableNotice(campaign: GroupedDropCampaign): string {
    if (campaign.campaignType === "sub_gift") {
      if (campaign.requiredSubs && campaign.requiredSubs > 0) {
        return campaign.requiredSubs === 1
          ? t("drops.non_farmable.sub_gift_count_one", {
              count: campaign.requiredSubs,
            })
          : t("drops.non_farmable.sub_gift_count_other", {
              count: campaign.requiredSubs,
            });
      }
      return t("drops.non_farmable.sub_gift_generic");
    }
    return t("drops.non_farmable.other");
  }

  function formatItemRequirement(
    drop: DropProgressItem,
    campaign: GroupedDropCampaign,
  ): string {
    if (drop.required_minutes > 0 && drop.is_farmable !== false) {
      return formatRequiredTime(drop.required_minutes);
    }
    const subs = drop.required_subs ?? campaign.requiredSubs;
    if (
      drop.campaign_type === "sub_gift" ||
      campaign.campaignType === "sub_gift" ||
      (subs && subs > 0)
    ) {
      return formatSubBadge(subs);
    }
    return t("drops.badge.special_condition");
  }

  function formatRequiredTime(mins: number): string {
    if (mins >= 60) {
      const h = Math.floor(mins / 60);
      const rem = mins % 60;
      return rem > 0
        ? t("drops.item.required_hours_mins", { hours: h, mins: rem })
        : t("drops.item.required_hours", { hours: h });
    }
    return t("drops.item.required_mins", { mins });
  }

  function formatEndTime(iso: string): string {
    const d = new Date(iso);
    const diffMs = d.getTime() - Date.now();
    const dateStr = d.toLocaleDateString(i18n.localeTag);
    if (Number.isNaN(diffMs) || diffMs <= 0) {
      return t("drops.ends", { date: dateStr });
    }
    const diffHours = Math.floor(diffMs / 3_600_000);
    if (diffHours < 1) {
      return t("drops.ends_soon");
    }
    if (diffHours < 48) {
      return t("drops.ends_in_hours", { hours: diffHours });
    }
    const diffDays = Math.ceil(diffHours / 24);
    return t("drops.ends_in_days", { days: diffDays, date: dateStr });
  }

  function itemStatus(
    item: DropProgressItem,
    campaign: GroupedDropCampaign,
  ): "claimed" | "ready" | "in_progress" | "pending" {
    if (item.is_claimed) return "claimed";
    if (item.required_minutes > 0 && item.current_minutes >= item.required_minutes) {
      return "ready";
    }
    if (
      item.current_minutes > 0 ||
      (campaign.isFarming && campaign.activeTier?.drop_id === item.drop_id)
    ) {
      return "in_progress";
    }
    return "pending";
  }
</script>

<section class="drops-tab">
  <div class="header-bar">
    <div>
      <h2>{t("drops.title", { count: campaigns.length })}</h2>
      <p class="sub">
        {t("drops.autoclaim")}
        <strong>
          {snapshot?.config.watching.auto_claim_drops ? t("drops.on") : t("drops.off")}
        </strong>
        • {t("drops.priority")}
        <strong>
          {snapshot?.config.watching.prioritize_active_drops ? t("drops.on") : t("drops.off")}
        </strong>
      </p>
    </div>
    <div class="actions">
      <button onclick={() => openUrl("https://www.twitch.tv/drops/inventory")}>
        {t("drops.btn.inventory")}
      </button>
      <button
        class="primary"
        disabled={!snapshot?.auth.authenticated || refreshing}
        onclick={refreshDrops}
      >
        {refreshing ? t("drops.btn.refreshing") : `↻ ${t("drops.btn.refresh")}`}
      </button>
    </div>
  </div>

  {#if autoFarm?.campaign_id}
    <div
      class="autofarm-banner"
      class:is-waiting={autoFarm.waiting_for_live}
      role="status"
    >
      <div class="autofarm-banner-text">
        <span
          class="live-dot"
          class:waiting-dot={autoFarm.waiting_for_live}
        ></span>
        <span>
          {#if autoFarm.waiting_for_live || !autoFarm.channel_display_name}
            {t("drops.autofarm.banner_waiting", {
              campaign: autoFarm.campaign_name ?? autoFarm.campaign_id,
            })}
          {:else}
            {t("drops.autofarm.banner_active", {
              campaign: autoFarm.campaign_name ?? autoFarm.campaign_id,
              channel: autoFarm.channel_display_name,
            })}
          {/if}
        </span>
      </div>
      <button
        class="stop-btn"
        type="button"
        disabled={stoppingAutoFarm}
        title={t("drops.autofarm.btn_stop_tip")}
        onclick={() => stopFarm()}
      >
        {t("drops.autofarm.btn_stop")}
      </button>
    </div>
  {/if}

  <DropsConflictBanner />

  {#if watchedWithoutDrops.length > 0 && !autoFarm?.campaign_id}
    <div class="no-drops-notice" role="status">
      <span class="notice-dot"></span>
      <span>
        {t("drops.notice.no_campaign_on_slots", {
          channels: watchedWithoutDrops
            .map((c) => (c.game ? `${c.name} (${c.game})` : c.name))
            .join(", "),
        })}
      </span>
    </div>
  {/if}

  {#if campaigns.length > 0}
    <div class="toolbar">
      <input
        class="search-input"
        type="search"
        placeholder={t("drops.search.placeholder")}
        bind:value={searchQuery}
      />
      <div class="filter-bar">
        <button
          class:active={filter === "farmable"}
          onclick={() => (filter = "farmable")}
        >
          {t("drops.filter.farmable", { count: filterCounts.farmable })}
        </button>
        <button
          class:active={filter === "all"}
          onclick={() => (filter = "all")}
        >
          {t("drops.filter.all", { count: filterCounts.all })}
        </button>
        <button
          class:active={filter === "in_progress"}
          onclick={() => (filter = "in_progress")}
        >
          {t("drops.filter.in_progress", { count: filterCounts.inProgress })}
        </button>
        <button
          class:active={filter === "linked"}
          onclick={() => (filter = "linked")}
        >
          {t("drops.filter.linked", { count: filterCounts.linked })}
        </button>
        <button
          class:active={filter === "completed"}
          onclick={() => (filter = "completed")}
        >
          {t("drops.filter.completed", { count: filterCounts.completed })}
        </button>
      </div>
    </div>
  {/if}

  {#if campaigns.length === 0}
    <div class="empty">{t("drops.empty")}</div>
  {:else if filteredCampaigns.length === 0}
    <div class="empty">{t("drops.empty_filtered")}</div>
  {:else}
    <div class="campaigns-list">
      {#each filteredCampaigns as campaign (campaign.id)}
        {@const expanded = isCampaignExpanded(campaign.id)}
        {@const showCompactBar =
          campaign.hasProgress || campaign.isFarming || campaign.isCompleted}
        <article
          class="campaign-card"
          class:is-farming={campaign.isFarming || campaign.isAutoFarmTarget}
          class:is-completed={campaign.isCompleted}
          class:is-non-farmable={!campaign.isFarmable}
        >
          <div
            class="campaign-header"
            role="button"
            tabindex="0"
            aria-expanded={expanded}
            title={t("drops.campaign.toggle_tip")}
            onclick={() => toggleCampaign(campaign.id)}
            onkeydown={(e) => handleHeaderKeydown(e, campaign.id)}
          >
            <div class="campaign-header-top">
              <div class="campaign-thumb-wrap">
                {#if campaign.imageUrl}
                  <img
                    class="campaign-thumb"
                    src={campaign.imageUrl}
                    alt={campaign.name}
                  />
                {:else}
                  <div class="campaign-thumb-fallback">
                    {campaign.gameName.slice(0, 2).toUpperCase()}
                  </div>
                {/if}
              </div>

              <div class="campaign-heading">
                <div class="campaign-title-row">
                  <h3 class="campaign-title">{campaign.name}</h3>
                  <div class="campaign-badges">
                    {#if campaign.isCompleted}
                      <span class="badge badge-completed">
                        {t("drops.badge.completed")}
                      </span>
                    {:else if campaign.isAutoFarmWaiting}
                      <span class="badge badge-waiting">
                        <span class="live-dot waiting-dot"></span>
                        {t("drops.autofarm.badge_waiting")}
                      </span>
                    {:else if campaign.isFarming}
                      <span class="badge badge-farming">
                        <span class="live-dot"></span>
                        {t("drops.autofarm.badge_farming")}
                      </span>
                    {/if}
                    {#if campaign.readyToClaimCount > 0}
                      <span class="badge badge-ready">
                        {t("drops.badge.ready_to_claim", {
                          count: campaign.readyToClaimCount,
                        })}
                      </span>
                    {/if}
                    {#if !campaign.isFarmable}
                {@const externalUrl =
                  campaign.detailsUrl ?? campaign.accountLinkUrl}
                <div
                  class="non-farmable-notice"
                  class:is-sub-gift={campaign.campaignType === "sub_gift"}
                  role="note"
                >
                  <span>{formatNonFarmableNotice(campaign)}</span>
                  {#if externalUrl}
                    <button
                      class="details-link-btn"
                      type="button"
                      title={t("drops.btn.view_details_tip")}
                      onclick={() => openUrl(externalUrl)}
                    >
                      {t("drops.btn.view_details")} ↗
                    </button>
                  {/if}
                </div>
              {/if}

              {#if campaign.requiresAccountLink && campaign.accountLinkUrl}
                      <button
                        class="badge badge-link-btn"
                        type="button"
                        title={t("drops.btn.link_account_tip")}
                        onclick={(e) => {
                          e.stopPropagation();
                          openUrl(campaign.accountLinkUrl!);
                        }}
                      >
                        {t("drops.badge.link_required")} ↗
                      </button>
                    {/if}
                  </div>
                </div>

                <div class="campaign-sub-row">
                  <span class="game-label">{campaign.gameName}</span>
                  {#if campaign.farmingChannels.length > 0}
                    <span class="sep">•</span>
                    <span class="farming-label">
                      {t("drops.campaign.farming_on", {
                        channels: campaign.farmingChannels.join(", "),
                      })}
                    </span>
                  {/if}
                  {#if campaign.endAt}
                    <span class="sep">•</span>
                    <span class="end-label">{formatEndTime(campaign.endAt)}</span>
                  {/if}
                </div>
              </div>

              <div class="campaign-summary-right">
                {#if campaign.isFarmable}
                  <div class="claimed-ratio">
                    {t("drops.campaign.claimed_ratio", {
                      claimed: campaign.claimedCount,
                      total: campaign.totalCount,
                    })}
                  </div>
                  {#if showCompactBar}
                    <div class="mini-progress">
                      <div class="bar-track mini-track">
                        <div
                          class="bar-fill"
                          class:completed={campaign.isCompleted}
                          style:width="{campaign.overallPercent}%"
                        ></div>
                      </div>
                      <span class="mini-pct">{campaign.overallPercent}%</span>
                    </div>
                  {/if}
                {/if}
              </div>

              <div class="campaign-action-col">
                {#if campaign.isCompleted}
                  <!-- Completed (100% claimed) campaigns never show Farm/Stop -->
                {:else if !campaign.isFarmable}
                  {#if campaign.campaignType === "sub_gift"}
                    <span
                      class="badge badge-sub-gift"
                      title={formatNonFarmableNotice(campaign)}
                    >
                      {formatSubBadge(campaign.requiredSubs)}
                    </span>
                  {:else}
                    <span
                      class="badge badge-non-farmable"
                      title={formatNonFarmableNotice(campaign)}
                    >
                      {t("drops.badge.non_farmable")}
                    </span>
                  {/if}
                {:else if campaign.isAutoFarmTarget}
                  <button
                    class="stop-btn"
                    type="button"
                    disabled={stoppingAutoFarm}
                    title={t("drops.autofarm.btn_stop_tip")}
                    onclick={(e) => stopFarm(e)}
                  >
                    {t("drops.autofarm.btn_stop")}
                  </button>
                {:else if !campaign.isCompleted}
                  <button
                    class="farm-btn"
                    type="button"
                    disabled={!snapshot?.auth.authenticated ||
                      farmingBusyId === campaign.id}
                    title={t("drops.autofarm.btn_farm_tip")}
                    onclick={(e) => startFarm(campaign, e)}
                  >
                    {farmingBusyId === campaign.id
                      ? t("drops.autofarm.btn_starting")
                      : t("drops.autofarm.btn_farm")}
                  </button>
                {/if}
              </div>

              <span class="chevron" class:open={expanded} aria-hidden="true">▸</span>
            </div>
          </div>

          {#if expanded}
            <div class="campaign-body">
              <div class="campaign-details">
                {#if campaign.description}
                  <p class="campaign-desc">{campaign.description}</p>
                {/if}
                <div class="campaign-eligibility">
                  {#if campaign.hasExternalGame}
                    <span class="meta-chip">
                      {t("drops.campaign.category_req", {
                        game: campaign.gameName,
                      })}
                    </span>
                  {:else}
                    <span class="meta-chip">
                      {t("drops.campaign.eligible_all_twitch")}
                    </span>
                  {/if}

                  {#if campaign.allowIsEnabled && campaign.allowedChannelIds.length > 0}
                    {#if campaign.eligibleMonitoredChannels.length > 0}
                      <span class="meta-chip">
                        {t("drops.campaign.eligible_channels_monitored", {
                          channels: campaign.eligibleMonitoredChannels.join(", "),
                        })}
                      </span>
                    {:else}
                      <span class="meta-chip">
                        {t("drops.campaign.eligible_channels_restricted", {
                          count: campaign.allowedChannelIds.length,
                        })}
                      </span>
                    {/if}
                  {/if}
                </div>
              </div>

              {#if !campaign.isFarmable}
                {@const externalUrl =
                  campaign.detailsUrl ?? campaign.accountLinkUrl}
                <div
                  class="non-farmable-notice"
                  class:is-sub-gift={campaign.campaignType === "sub_gift"}
                  role="note"
                >
                  <span>{formatNonFarmableNotice(campaign)}</span>
                  {#if externalUrl}
                    <button
                      class="details-link-btn"
                      type="button"
                      title={t("drops.btn.view_details_tip")}
                      onclick={() => openUrl(externalUrl)}
                    >
                      {t("drops.btn.view_details")} ↗
                    </button>
                  {/if}
                </div>
              {/if}

              {#if campaign.requiresAccountLink && campaign.accountLinkUrl}
                <div
                  class="account-warning"
                  title={t("drops.btn.link_account_tip")}
                >
                  <span>{t("drops.account_unlinked_warn")}</span>
                  <button
                    class="link-account-btn"
                    type="button"
                    title={t("drops.btn.link_account_tip")}
                    onclick={() => openUrl(campaign.accountLinkUrl!)}
                  >
                    {t("drops.btn.link_account")} ↗
                  </button>
                </div>
              {/if}

              <div class="items-grid">
                {#each campaign.items as drop (`${drop.campaign_id}::${drop.drop_id || drop.benefit_name}`)}
                  {@const percent = drop.is_claimed
                    ? 100
                    : pct(drop.current_minutes, drop.required_minutes)}
                  {@const status = itemStatus(drop, campaign)}
                  <div
                    class="item-card"
                    class:is-claimed={status === "claimed"}
                    class:is-ready={status === "ready"}
                    class:is-active={status === "in_progress"}
                  >
                    <div class="item-top">
                      {#if drop.image_url}
                        <img
                          class="item-img"
                          src={drop.image_url}
                          alt={drop.benefit_name}
                        />
                      {:else}
                        <div class="item-img-fallback">★</div>
                      {/if}
                      <div class="item-meta">
                        <div class="item-name" title={drop.benefit_name}>
                          {drop.benefit_name}
                        </div>
                        <div class="item-req">
                          {formatItemRequirement(drop, campaign)}
                        </div>
                      </div>
                      <div class="item-status-col">
                        {#if status === "claimed"}
                          <span class="pill claimed">
                            {t("drops.item.status.claimed")}
                          </span>
                        {:else if drop.is_farmable === false || drop.required_minutes <= 0}
                          <span class="pill non-farmable">
                            {drop.campaign_type === "sub_gift" ||
                            campaign.campaignType === "sub_gift"
                              ? t("drops.badge.sub_required")
                              : t("drops.badge.special_condition")}
                          </span>
                        {:else if status === "ready" && drop.drop_instance_id}
                          <button
                            class="primary small-claim"
                            type="button"
                            disabled={claimingId === drop.drop_instance_id}
                            onclick={() => claimDrop(drop.drop_instance_id!)}
                          >
                            {claimingId === drop.drop_instance_id
                              ? "..."
                              : t("drops.claim_now")}
                          </button>
                        {:else if status === "ready"}
                          <span class="pill ready">
                            {t("drops.item.status.ready")}
                          </span>
                        {:else if status === "in_progress"}
                          <span class="pill progress">
                            {t("drops.item.status.in_progress")}
                          </span>
                        {:else}
                          <span class="pill pending">
                            {t("drops.item.status.pending")}
                          </span>
                        {/if}
                      </div>
                    </div>

                    {#if drop.required_minutes > 0 && drop.is_farmable !== false}
                      <div class="bar-track">
                        <div
                          class="bar-fill"
                          class:completed={status === "claimed" ||
                            status === "ready"}
                          style:width="{percent}%"
                        ></div>
                      </div>

                      <div class="bar-footer">
                        <span>
                          {t("drops.progress_mins", {
                            cur: drop.is_claimed
                              ? drop.required_minutes
                              : drop.current_minutes,
                            req: drop.required_minutes,
                          })}
                        </span>
                        <span>{percent}%</span>
                      </div>
                    {/if}
                  </div>
                {/each}
              </div>
            </div>
          {/if}
        </article>
      {/each}
    </div>
  {/if}

  <div class="history-section">
    <h3>{t("drops.history.title", { count: history.length })}</h3>
    {#if history.length === 0}
      <p class="sub">{t("drops.history.empty")}</p>
    {:else}
      <div class="history-list">
        {#each history as item (item.drop_id + item.claimed_at)}
          <div class="history-row">
            <strong>{item.benefit_name}</strong>
            <span class="sub">{item.game_name} • {item.campaign_name}</span>
            <span class="date">
              {new Date(item.claimed_at).toLocaleString(i18n.localeTag)}
            </span>
          </div>
        {/each}
      </div>
    {/if}
  </div>
</section>

<style>
  .drops-tab {
    display: flex;
    flex-direction: column;
    gap: 10px;
    height: 100%;
    overflow-y: auto;
    padding-right: 2px;
  }

  .header-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
  }

  .header-bar h2 {
    font-size: 15px;
  }

  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }

  .actions {
    display: flex;
    gap: 8px;
  }

  .autofarm-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    padding: 8px 12px;
    border-radius: 8px;
    background: rgba(145, 70, 255, 0.14);
    border: 1px solid rgba(145, 70, 255, 0.45);
    color: var(--text);
    font-size: 12px;
  }

  .autofarm-banner.is-waiting {
    background: rgba(245, 158, 11, 0.12);
    border-color: rgba(245, 158, 11, 0.45);
  }

  .autofarm-banner-text {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }

  .search-input {
    min-width: 220px;
    flex: 1;
    max-width: 360px;
    font-size: 12px;
    padding: 6px 10px;
  }

  .filter-bar {
    display: flex;
    gap: 5px;
    flex-wrap: wrap;
  }

  .filter-bar button {
    font-size: 12px;
    padding: 5px 10px;
  }

  .filter-bar button.active {
    border-color: var(--accent);
    background: rgba(145, 70, 255, 0.2);
    color: #fff;
  }

  .campaigns-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .campaign-card {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow: hidden;
  }

  .campaign-card.is-farming {
    border-color: rgba(145, 70, 255, 0.48);
  }

  .campaign-card.is-completed {
    opacity: 0.85;
  }

  .campaign-card.is-non-farmable {
    opacity: 0.9;
    border-style: dashed;
  }

  .campaign-header {
    padding: 9px 12px;
    cursor: pointer;
    user-select: none;
    transition: background 0.12s ease;
  }

  .campaign-header:hover {
    background: rgba(255, 255, 255, 0.025);
  }

  .campaign-header:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }

  .campaign-header-top {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .campaign-thumb-wrap {
    flex-shrink: 0;
  }

  .campaign-thumb,
  .campaign-thumb-fallback {
    width: 38px;
    height: 38px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--bg);
  }

  .campaign-thumb {
    object-fit: cover;
    display: block;
  }

  .campaign-thumb-fallback {
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 12px;
    font-weight: 700;
    color: var(--text-muted);
  }

  .campaign-heading {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .campaign-title-row {
    display: flex;
    align-items: center;
    gap: 7px;
    flex-wrap: wrap;
  }

  .campaign-title {
    font-size: 13px;
    font-weight: 700;
    margin: 0;
  }

  .campaign-badges {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
  }

  .badge {
    font-size: 10px;
    font-weight: 700;
    padding: 1px 7px;
    border-radius: 999px;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    line-height: 1.4;
  }

  .badge-farming {
    background: rgba(145, 70, 255, 0.2);
    border: 1px solid rgba(145, 70, 255, 0.45);
    color: #e9d5ff;
  }

  .badge-waiting {
    background: rgba(245, 158, 11, 0.16);
    border: 1px solid rgba(245, 158, 11, 0.45);
    color: #fde68a;
  }

  .live-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    background: #4ade80;
    flex-shrink: 0;
  }

  .live-dot.waiting-dot {
    background: #f59e0b;
  }

  .badge-ready {
    background: rgba(34, 197, 94, 0.18);
    border: 1px solid rgba(34, 197, 94, 0.42);
    color: #bbf7d0;
  }

  .badge-completed {
    background: rgba(34, 197, 94, 0.14);
    border: 1px solid rgba(34, 197, 94, 0.35);
    color: #86efac;
  }

  .badge-link-btn {
    background: rgba(245, 158, 11, 0.18);
    border: 1px solid rgba(245, 158, 11, 0.55);
    color: #fde68a;
    cursor: pointer;
  }

  .badge-link-btn:hover {
    background: rgba(245, 158, 11, 0.3);
  }

  .badge-sub-gift {
    background: rgba(236, 72, 153, 0.14);
    border: 1px solid rgba(236, 72, 153, 0.42);
    color: #fbcfe8;
    font-size: 11px;
    padding: 3px 9px;
  }

  .badge-non-farmable {
    background: rgba(148, 163, 184, 0.14);
    border: 1px solid rgba(148, 163, 184, 0.35);
    color: #cbd5e1;
    font-size: 11px;
    padding: 3px 9px;
  }

  .non-farmable-notice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    padding: 8px 11px;
    border-radius: 7px;
    background: rgba(148, 163, 184, 0.1);
    border: 1px solid rgba(148, 163, 184, 0.32);
    color: var(--text);
    font-size: 12px;
  }

  .non-farmable-notice.is-sub-gift {
    background: rgba(236, 72, 153, 0.09);
    border-color: rgba(236, 72, 153, 0.35);
    color: #fce7f3;
  }

  .details-link-btn {
    font-size: 11.5px;
    font-weight: 600;
    padding: 4px 10px;
    border-radius: 6px;
    border: 1px solid rgba(255, 255, 255, 0.22);
    background: rgba(255, 255, 255, 0.07);
    color: var(--text);
    flex-shrink: 0;
  }

  .details-link-btn:hover {
    background: rgba(255, 255, 255, 0.14);
    color: #fff;
  }

  .pill.non-farmable {
    background: rgba(148, 163, 184, 0.14);
    border: 1px solid rgba(148, 163, 184, 0.32);
    color: #cbd5e1;
  }

  .campaign-sub-row {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
    font-size: 11.5px;
    color: var(--text-muted);
  }

  .game-label {
    color: var(--text);
    opacity: 0.85;
    font-weight: 500;
  }

  .farming-label {
    color: #d8b4fe;
  }

  .sep {
    opacity: 0.45;
  }

  .campaign-summary-right {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 4px;
    flex-shrink: 0;
    min-width: 96px;
  }

  .claimed-ratio {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--text);
  }

  .mini-progress {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 110px;
  }

  .mini-track {
    height: 4px;
  }

  .mini-pct {
    font-size: 10.5px;
    font-family: Consolas, monospace;
    color: var(--text-muted);
    min-width: 28px;
    text-align: right;
  }

  .campaign-action-col {
    flex-shrink: 0;
  }

  .farm-btn {
    font-size: 11.5px;
    font-weight: 600;
    padding: 4px 11px;
    border-radius: 6px;
    border: 1px solid rgba(145, 70, 255, 0.55);
    background: rgba(145, 70, 255, 0.18);
    color: #e9d5ff;
  }

  .farm-btn:hover:not(:disabled) {
    background: rgba(145, 70, 255, 0.32);
    color: #fff;
  }

  .stop-btn {
    font-size: 11.5px;
    font-weight: 600;
    padding: 4px 11px;
    border-radius: 6px;
    border: 1px solid rgba(239, 68, 68, 0.55);
    background: rgba(239, 68, 68, 0.18);
    color: #fecaca;
  }

  .stop-btn:hover:not(:disabled) {
    background: rgba(239, 68, 68, 0.32);
    color: #fff;
  }

  .chevron {
    font-size: 13px;
    color: var(--text-muted);
    flex-shrink: 0;
    transition: transform 0.14s ease;
    display: inline-block;
    width: 14px;
    text-align: center;
  }

  .chevron.open {
    transform: rotate(90deg);
  }

  .campaign-body {
    border-top: 1px solid var(--border);
    padding: 12px 14px 14px;
    background: rgba(0, 0, 0, 0.14);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .campaign-details {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .campaign-desc {
    font-size: 12px;
    color: var(--text-muted);
    line-height: 1.4;
    margin: 0;
  }

  .campaign-eligibility {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .meta-chip {
    font-size: 11px;
    color: var(--text-muted);
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 5px;
    padding: 2px 8px;
  }

  .items-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(265px, 1fr));
    gap: 8px;
  }

  .item-card {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 7px;
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 7px;
  }

  .item-card.is-active {
    border-color: rgba(145, 70, 255, 0.4);
  }

  .item-card.is-ready {
    border-color: rgba(34, 197, 94, 0.45);
  }

  .item-card.is-claimed {
    opacity: 0.78;
  }

  .item-top {
    display: flex;
    align-items: center;
    gap: 9px;
  }

  .item-img,
  .item-img-fallback {
    width: 38px;
    height: 38px;
    border-radius: 5px;
    background: var(--bg);
    border: 1px solid var(--border);
    flex-shrink: 0;
  }

  .item-img {
    object-fit: cover;
    display: block;
  }

  .item-img-fallback {
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 14px;
    color: var(--text-muted);
  }

  .item-meta {
    flex: 1;
    min-width: 0;
  }

  .item-name {
    font-weight: 600;
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .item-req {
    font-size: 11px;
    color: var(--text-muted);
  }

  .item-status-col {
    flex-shrink: 0;
  }

  .small-claim {
    font-size: 11px;
    padding: 3px 9px;
  }

  .pill {
    font-size: 10px;
    font-weight: 700;
    padding: 2px 7px;
    border-radius: 999px;
    white-space: nowrap;
  }

  .pill.claimed {
    background: rgba(34, 197, 94, 0.16);
    color: #86efac;
  }

  .pill.ready {
    background: rgba(34, 197, 94, 0.22);
    color: #bbf7d0;
  }

  .pill.progress {
    background: rgba(145, 70, 255, 0.2);
    color: #d8b4fe;
  }

  .pill.pending {
    background: var(--surface-2);
    color: var(--text-muted);
  }

  .account-warning {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    background: rgba(245, 158, 11, 0.14);
    border: 1px solid rgba(245, 158, 11, 0.5);
    color: #fde68a;
    border-radius: 6px;
    padding: 7px 10px;
    font-size: 11.5px;
  }

  .link-account-btn {
    font-size: 11px;
    font-weight: 600;
    padding: 3px 8px;
    border-radius: 5px;
    background: rgba(245, 158, 11, 0.22);
    border: 1px solid rgba(245, 158, 11, 0.6);
    color: #fef3c7;
  }

  .link-account-btn:hover {
    background: rgba(245, 158, 11, 0.35);
  }

  .no-drops-notice {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
    border-radius: 8px;
    background: rgba(148, 163, 184, 0.1);
    border: 1px solid rgba(148, 163, 184, 0.32);
    color: var(--text-muted);
    font-size: 12px;
  }

  .notice-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: #f59e0b;
    flex-shrink: 0;
  }

  .bar-track {
    flex: 1;
    height: 6px;
    background: var(--bg);
    border-radius: 4px;
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    background: var(--accent);
    transition: width 0.2s ease;
  }

  .bar-fill.completed {
    background: #22c55e;
  }

  .bar-footer {
    display: flex;
    justify-content: space-between;
    font-size: 11px;
    color: var(--text-muted);
    font-family: Consolas, monospace;
  }

  .empty {
    background: var(--surface);
    border: 1px dashed var(--border);
    border-radius: 8px;
    padding: 24px;
    text-align: center;
    color: var(--text-muted);
  }

  .history-section {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .history-section h3 {
    font-size: 14px;
  }

  .history-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .history-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    padding: 6px 8px;
    background: var(--bg);
    border-radius: 6px;
    font-size: 12px;
    flex-wrap: wrap;
  }

  .date {
    color: var(--text-muted);
  }
</style>
