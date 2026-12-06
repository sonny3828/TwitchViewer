<script lang="ts">
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";

  let refreshing = $state(false);
  let claimingId = $state<string | null>(null);

  const snapshot = $derived(appStore.snapshot);
  const drops = $derived(snapshot?.drops ?? []);
  const history = $derived(snapshot?.claimed_drops_history ?? []);

  async function refreshDrops() {
    refreshing = true;
    try {
      const n = await api.refreshDropsNow();
      appStore.notify(`${n} Drop(s) actif(s) synchronisé(s).`);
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
        appStore.notify("Drop réclamé avec succès !");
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
      <h2>Campagnes Twitch Drops en cours ({drops.length})</h2>
      <p class="sub">
        Auto-Claim :
        <strong>{snapshot?.config.watching.auto_claim_drops ? "Activé" : "Désactivé"}</strong>
        • Priorité Drops :
        <strong>{snapshot?.config.watching.prioritize_active_drops ? "Activée" : "Désactivée"}</strong>
      </p>
    </div>
    <div class="actions">
      <button onclick={() => openUrl("https://www.twitch.tv/drops/inventory")}>
        Ouvrir l'inventaire Twitch
      </button>
      <button
        class="primary"
        disabled={!snapshot?.auth.authenticated || refreshing}
        onclick={refreshDrops}
      >
        {refreshing ? "Synchronisation..." : "↻ Actualiser les Drops"}
      </button>
    </div>
  </div>

  {#if drops.length === 0}
    <div class="empty">
      Aucun Drop en progression détecté pour le moment. Les campagnes actives apparaîtront automatiquement dès qu'une chaîne éligible est regardée.
    </div>
  {:else}
    <div class="drops-grid">
      {#each drops as drop (drop.drop_id)}
        {@const percent = pct(drop.current_minutes, drop.required_minutes)}
        <div class="drop-card">
          <div class="drop-top">
            {#if drop.image_url}
              <img class="drop-img" src={drop.image_url} alt={drop.benefit_name} />
            {/if}
            <div class="drop-meta">
              <div class="drop-title">{drop.benefit_name}</div>
              <div class="drop-sub">{drop.game_name} — {drop.campaign_name}</div>
            </div>
            {#if drop.is_claimed}
              <span class="pill claimed">Réclamé</span>
            {:else if percent >= 100 && drop.drop_instance_id}
              <button
                class="primary"
                disabled={claimingId === drop.drop_instance_id}
                onclick={() => claimDrop(drop.drop_instance_id!)}
              >
                {claimingId === drop.drop_instance_id ? "..." : "Réclamer"}
              </button>
            {:else}
              <span class="pill progress">{percent}%</span>
            {/if}
          </div>
          <div class="bar-track">
            <div class="bar-fill" style:width="{percent}%"></div>
          </div>
          <div class="bar-footer">
            <span>{drop.current_minutes} / {drop.required_minutes} min</span>
            {#if drop.end_at}
              <span>Fin : {new Date(drop.end_at).toLocaleDateString("fr-FR")}</span>
            {/if}
          </div>
        </div>
      {/each}
    </div>
  {/if}

  <div class="history-section">
    <h3>Historique des Drops réclamés ({history.length})</h3>
    {#if history.length === 0}
      <p class="sub">Aucun Drop réclamé enregistré pour le moment.</p>
    {:else}
      <div class="history-list">
        {#each history as item (item.drop_id + item.claimed_at)}
          <div class="history-row">
            <strong>{item.benefit_name}</strong>
            <span class="sub">{item.game_name} • {item.campaign_name}</span>
            <span class="date">{new Date(item.claimed_at).toLocaleString("fr-FR")}</span>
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
