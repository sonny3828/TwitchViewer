<script lang="ts">
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import ChannelRow from "./ChannelRow.svelte";

  let newLogin = $state("");
  let adding = $state(false);
  let refreshing = $state(false);
  let search = $state("");
  let filter = $state<"all" | "online" | "watching" | "chat">("all");
  let draggedIndex = $state<number | null>(null);

  const snapshot = $derived(appStore.snapshot);
  const channels = $derived(snapshot?.config.channels ?? []);
  const runtimeMap = $derived(snapshot?.channels_runtime ?? {});

  const filteredChannels = $derived.by(() => {
    const q = search.trim().toLowerCase();
    return channels.filter((ch) => {
      const rt = runtimeMap[ch.channel_id];
      if (filter === "online" && !rt?.is_live) return false;
      if (filter === "watching" && !rt?.is_watching) return false;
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
  const watchingCount = $derived(
    channels.filter((c) => runtimeMap[c.channel_id]?.is_watching).length,
  );
  const ircChatsCount = $derived(
    channels.filter((c) => runtimeMap[c.channel_id]?.irc_joined).length,
  );

  async function handleAdd(e: SubmitEvent) {
    e.preventDefault();
    const login = newLogin.trim();
    if (!login) return;
    adding = true;
    try {
      const added = await api.addChannel(login);
      newLogin = "";
      appStore.notify(`Chaîne ${added.display_name} ajoutée.`);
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
      appStore.notify(`${n} chaîne(s) actualisée(s) (statuts + points hors ligne).`);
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
  <div class="toolbar">
    <form class="add-form" onsubmit={handleAdd}>
      <input
        type="text"
        placeholder="Ajouter une chaîne (pseudo Twitch)..."
        bind:value={newLogin}
        disabled={!snapshot?.auth.authenticated || adding}
      />
      <button
        class="primary"
        type="submit"
        disabled={!snapshot?.auth.authenticated || adding || !newLogin.trim()}
      >
        {adding ? "Ajout..." : "+ Ajouter"}
      </button>
    </form>

    <div class="filters">
      <input
        type="text"
        class="search"
        placeholder="Rechercher..."
        bind:value={search}
      />
      <button class:active={filter === "all"} onclick={() => (filter = "all")}>
        Toutes ({channels.length})
      </button>
      <button
        class:active={filter === "online"}
        onclick={() => (filter = "online")}
      >
        En ligne ({onlineCount})
      </button>
      <button
        class:active={filter === "watching"}
        onclick={() => (filter = "watching")}
      >
        Visionnage actif ({watchingCount})
      </button>
      <button
        class:active={filter === "chat"}
        onclick={() => (filter = "chat")}
      >
        Présent chat ({ircChatsCount})
      </button>
      <button
        disabled={!snapshot?.auth.authenticated || refreshing}
        onclick={handleRefresh}
      >
        {refreshing ? "Sync..." : "↻ Actualiser points"}
      </button>
    </div>
  </div>

  {#if !snapshot?.auth.authenticated}
    <div class="empty-state">
      Connecte ton compte Twitch pour ajouter des chaînes, consulter tes points (en ligne et hors ligne) et lancer la récolte automatique.
    </div>
  {:else if channels.length === 0}
    <div class="empty-state">
      Aucune chaîne configurée. Ajoute un pseudo Twitch ci-dessus pour commencer.
    </div>
  {:else if filteredChannels.length === 0}
    <div class="empty-state">Aucune chaîne ne correspond au filtre actif.</div>
  {:else}
    <div class="list" role="list">
      {#each filteredChannels as ch (ch.channel_id)}
        {@const realIdx = channels.findIndex((c) => c.channel_id === ch.channel_id)}
        <ChannelRow
          channel={ch}
          runtime={runtimeMap[ch.channel_id]}
          globalAutoSend={snapshot.config.giveaways.auto_send_global}
          index={realIdx}
          total={channels.length}
          onMove={moveChannel}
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
    gap: 12px;
    height: 100%;
    min-height: 0;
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
