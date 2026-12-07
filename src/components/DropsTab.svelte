<script lang="ts">
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import { i18n, t } from "../i18n/index.svelte";
  import DropsConflictBanner from "./DropsConflictBanner.svelte";

  let refreshing = $state(false);
  let claimingId = $state<string | null>(null);

  const snapshot = $derived(appStore.snapshot);
  const drops = $derived(snapshot?.drops ?? []);
  const history = $derived(snapshot?.claimed_drops_history ?? []);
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

  async function refreshDrops() {
    refreshing = true;
    try {
      const n = await api.refreshDropsNow();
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

  function pct(cur: number, req: number): number {
    if (req <= 0) return 0;
    return Math.min(100, Math.round((cur / req) * 100));
  }
</script>

<section class="drops-tab">
  <div class="header-bar">
    <div>
      <h2>{t("drops.title", { count: drops.length })}</h2>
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

  <DropsConflictBanner />

  {#if watchedWithoutDrops.length > 0}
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

  {#if drops.length === 0}
    <div class="empty">{t("drops.empty")}</div>
  {:else}
    <div class="drops-grid">
      {#each drops as drop (`${drop.campaign_id}::${drop.drop_id || drop.benefit_name}`)}
        {@const percent = pct(drop.current_minutes, drop.required_minutes)}
        {@const gameLabel = drop.game_name?.trim() || t("drops.fallback_game")}
        <div class="drop-card">
          <div class="drop-top">
            {#if drop.image_url}
              <img class="drop-img" src={drop.image_url} alt={drop.benefit_name} />
            {/if}
            <div class="drop-meta">
              <div class="drop-title">{drop.benefit_name}</div>
              <div class="drop-sub">
                {drop.campaign_name ? `${gameLabel} — ${drop.campaign_name}` : gameLabel}
              </div>
            </div>
            {#if drop.is_claimed}
              <span class="pill claimed">{t("drops.claimed")}</span>
            {:else if percent >= 100 && drop.drop_instance_id}
              <button
                class="primary"
                disabled={claimingId === drop.drop_instance_id}
                onclick={() => claimDrop(drop.drop_instance_id!)}
              >
                {claimingId === drop.drop_instance_id ? "..." : t("drops.claim_now")}
              </button>
            {:else}
              <span class="pill progress">{percent}%</span>
            {/if}
          </div>
          {#if drop.requires_account_link && drop.account_link_url}
            <div
              class="account-warning"
              title={t("drops.btn.link_account_tip")}
            >
              <span>{t("drops.account_unlinked_warn")}</span>
              <button
                class="link-account-btn"
                title={t("drops.btn.link_account_tip")}
                onclick={() => openUrl(drop.account_link_url!)}
              >
                {t("drops.btn.link_account")} ↗
              </button>
            </div>
          {/if}
          <div class="bar-track">
            <div class="bar-fill" style:width="{percent}%"></div>
          </div>
          <div class="bar-footer">
            <span>
              {t("drops.progress_mins", {
                cur: drop.current_minutes,
                req: drop.required_minutes,
              })}
            </span>
            {#if drop.end_at}
              <span>
                {t("drops.ends", {
                  date: new Date(drop.end_at).toLocaleDateString(i18n.localeTag),
                })}
              </span>
            {/if}
          </div>
        </div>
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
    gap: 14px;
    height: 100%;
    overflow-y: auto;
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

  .drops-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
    gap: 10px;
  }

  .drop-card {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .drop-top {
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .drop-img {
    width: 44px;
    height: 44px;
    border-radius: 6px;
    object-fit: cover;
    background: var(--bg);
  }

  .drop-meta {
    flex: 1;
    min-width: 0;
  }

  .drop-title {
    font-weight: 600;
    font-size: 13px;
  }

  .drop-sub {
    font-size: 12px;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .pill {
    font-size: 11px;
    font-weight: 700;
    padding: 2px 8px;
    border-radius: 999px;
  }

  .pill.claimed {
    background: rgba(34, 197, 94, 0.16);
    color: #86efac;
  }

  .pill.progress {
    background: rgba(145, 70, 255, 0.2);
    color: #d8b4fe;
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
    padding: 6px 9px;
    font-size: 11px;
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
    height: 7px;
    background: var(--bg);
    border-radius: 4px;
    overflow: hidden;
  }

  .bar-fill {
    height: 100%;
    background: var(--accent);
  }

  .bar-footer {
    display: flex;
    justify-content: space-between;
    font-size: 11px;
    color: var(--text-muted);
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
