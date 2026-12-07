<script lang="ts">
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import { t } from "../i18n/index.svelte";

  let selecting = $state(false);

  const snapshot = $derived(appStore.snapshot);
  const channels = $derived(snapshot?.config.channels ?? []);
  const runtimeMap = $derived(snapshot?.channels_runtime ?? {});
  const hasConflict = $derived(Boolean(snapshot?.drops_conflict));

  const slot1Login = $derived(snapshot?.slot_1?.toLowerCase() ?? null);
  const slot2Login = $derived(snapshot?.slot_2?.toLowerCase() ?? null);

  function resolveSlot(login: string | null) {
    if (!login) return null;
    const ch = channels.find((c) => c.login.toLowerCase() === login);
    if (!ch) return null;
    const rt = runtimeMap[ch.channel_id];
    const gameOrCampaign =
      rt?.active_drop_campaign_name?.trim() ||
      rt?.game_name?.trim() ||
      t("drops.fallback_game");
    return {
      login: ch.login,
      displayName: ch.display_name,
      gameOrCampaign,
      gameName: rt?.game_name?.trim() || null,
      campaignName: rt?.active_drop_campaign_name?.trim() || null,
    };
  }

  const slot1 = $derived(resolveSlot(slot1Login));
  const slot2 = $derived(resolveSlot(slot2Login));

  async function chooseChannel(login: string, displayName: string) {
    if (selecting) return;
    selecting = true;
    try {
      await api.selectDropsFocusChannel(login);
      appStore.notify(t("drops.conflict.toast_chosen", { name: displayName }));
    } catch (err) {
      appStore.setError(err);
    } finally {
      selecting = false;
    }
  }
</script>

{#if hasConflict && slot1 && slot2}
  <div class="drops-conflict-banner" role="alert">
    <div class="conflict-head">
      <span class="conflict-pill">{t("drops.conflict.badge")}</span>
      <strong>{t("drops.conflict.title")}</strong>
    </div>
    <p class="conflict-desc">{t("drops.conflict.desc")}</p>
    <div class="conflict-actions">
      <button
        class="conflict-choice-btn"
        disabled={selecting}
        onclick={() => chooseChannel(slot1.login, slot1.displayName)}
      >
        <span class="choice-main">
          {t("drops.conflict.choose_btn", { name: slot1.displayName })}
        </span>
        <span class="choice-sub">
          {t("slots.card.slot1")} • {slot1.gameOrCampaign}
        </span>
      </button>

      <button
        class="conflict-choice-btn"
        disabled={selecting}
        onclick={() => chooseChannel(slot2.login, slot2.displayName)}
      >
        <span class="choice-main">
          {t("drops.conflict.choose_btn", { name: slot2.displayName })}
        </span>
        <span class="choice-sub">
          {t("slots.card.slot2")} • {slot2.gameOrCampaign}
        </span>
      </button>
    </div>
  </div>
{/if}

<style>
  .drops-conflict-banner {
    background: linear-gradient(
      135deg,
      rgba(245, 158, 11, 0.14),
      rgba(145, 70, 255, 0.14)
    );
    border: 1px solid rgba(245, 158, 11, 0.55);
    border-radius: 10px;
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .conflict-head {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    font-size: 13px;
  }

  .conflict-pill {
    font-size: 10px;
    font-weight: 800;
    letter-spacing: 0.4px;
    text-transform: uppercase;
    padding: 2px 7px;
    border-radius: 999px;
    background: rgba(245, 158, 11, 0.25);
    border: 1px solid rgba(245, 158, 11, 0.6);
    color: #fde68a;
  }

  .conflict-desc {
    margin: 0;
    font-size: 12px;
    color: var(--text-muted);
    line-height: 1.45;
  }

  .conflict-actions {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
    margin-top: 2px;
  }

  .conflict-choice-btn {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 2px;
    padding: 9px 12px;
    border-radius: 8px;
    background: rgba(145, 70, 255, 0.16);
    border: 1px solid rgba(145, 70, 255, 0.5);
    color: var(--text);
    text-align: left;
    cursor: pointer;
    transition: background 0.15s, border-color 0.15s, transform 0.1s;
  }

  .conflict-choice-btn:hover:not(:disabled) {
    background: rgba(145, 70, 255, 0.28);
    border-color: #a970ff;
    transform: translateY(-1px);
  }

  .choice-main {
    font-size: 12.5px;
    font-weight: 700;
    color: #ede9fe;
  }

  .choice-sub {
    font-size: 11px;
    color: var(--text-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 100%;
  }

  @media (max-width: 680px) {
    .conflict-actions {
      grid-template-columns: 1fr;
    }
  }
</style>
