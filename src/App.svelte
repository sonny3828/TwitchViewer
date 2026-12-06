<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { api } from "./lib/api";
  import { appStore } from "./lib/store.svelte";
  import AuthModal from "./components/AuthModal.svelte";
  import ChannelsTab from "./components/ChannelsTab.svelte";
  import DropsTab from "./components/DropsTab.svelte";
  import LogsStatsTab from "./components/LogsStatsTab.svelte";
  import SettingsTab from "./components/SettingsTab.svelte";

  type TabId = "channels" | "drops" | "stats" | "settings";

  let activeTab = $state<TabId>("channels");
  let showAuthModal = $state(false);

  const snapshot = $derived(appStore.snapshot);
  const watchingCount = $derived(
    Object.values(snapshot?.channels_runtime ?? {}).filter((c) => c.is_watching)
      .length,
  );
  const ircChatsCount = $derived(
    Object.values(snapshot?.channels_runtime ?? {}).filter((c) => c.irc_joined)
      .length,
  );

  async function togglePause() {
    if (!snapshot) return;
    try {
      await api.setPaused(!snapshot.paused);
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function handleLogout() {
    try {
      await api.logoutTwitch();
      appStore.notify("Déconnecté du compte Twitch.");
    } catch (e) {
      appStore.setError(e);
    }
  }

  onMount(() => {
    appStore.init();
  });

  onDestroy(() => {
    appStore.destroy();
  });
</script>

<div class="layout">
  <header class="topbar">
    <div class="brand-area">
      <span class="engine-dot" class:paused={snapshot?.paused}></span>
      <h1>TwitchViewer</h1>

      {#if snapshot}
        <span class="pill">
          {snapshot.paused
            ? "En pause"
            : `${watchingCount} visionnage${watchingCount > 1 ? "s" : ""} actif${watchingCount > 1 ? "s" : ""} / ${ircChatsCount} chat${ircChatsCount > 1 ? "s" : ""} surveillé${ircChatsCount > 1 ? "s" : ""}`}
        </span>
        <span
          class="sock-pill"
          class:sock-ok={snapshot.hermes_connected}
          title="WebSocket temps réel Twitch Hermes"
        >
          Hermes
        </span>
        <span
          class="sock-pill"
          class:sock-ok={snapshot.irc_connected}
          title="WebSocket Chat IRC multiplexé"
        >
          IRC
        </span>
      {/if}
    </div>

    <div class="right-area">
      {#if snapshot}
        <span class="ram-chip" title="Mémoire du processus Rust natif">
          {snapshot.memory.working_set_mb.toFixed(1)} Mo
        </span>

        <button class="primary" onclick={togglePause}>
          {snapshot.paused ? "▶ Reprendre" : "⏸ Pause"}
        </button>

        {#if snapshot.auth.authenticated}
          <div class="user-box">
            <span class="user-name">{snapshot.auth.login}</span>
            <button class="small" onclick={handleLogout}>Déconnexion</button>
          </div>
        {:else}
          <button class="primary" onclick={() => (showAuthModal = true)}>
            Connexion Twitch
          </button>
        {/if}
      {/if}
    </div>
  </header>

  {#if snapshot?.auth.token_expired}
    <div class="alert warn">
      <span>Ton token OAuth Twitch a expiré. Reconnecte-toi pour reprendre la récolte.</span>
      <button class="primary small" onclick={() => (showAuthModal = true)}>
        Se reconnecter
      </button>
    </div>
  {/if}

  {#if snapshot?.auth.authenticated && snapshot.config.giveaways.auto_send_global && !snapshot.auth.has_chat_edit}
    <div class="alert warn">
      <span>L'envoi auto chat est activé mais ton token ne possède pas le scope <code>chat:edit</code>.</span>
    </div>
  {/if}

  {#if appStore.error}
    <div class="alert err">
      <span>{appStore.error}</span>
      <button class="small" onclick={() => appStore.clearError()}>✕</button>
    </div>
  {/if}

  {#if appStore.toast}
    <div class="alert ok">{appStore.toast}</div>
  {/if}

  <nav class="nav-tabs">
    <button
      class:active={activeTab === "channels"}
      onclick={() => (activeTab = "channels")}
    >
      Chaînes ({snapshot?.config.channels.length ?? 0})
    </button>
    <button
      class:active={activeTab === "drops"}
      onclick={() => (activeTab = "drops")}
    >
      Twitch Drops ({snapshot?.drops.length ?? 0})
    </button>
    <button
      class:active={activeTab === "stats"}
      onclick={() => (activeTab = "stats")}
    >
      Statistiques &amp; Logs
    </button>
    <button
      class:active={activeTab === "settings"}
      onclick={() => (activeTab = "settings")}
    >
      Paramètres
    </button>
  </nav>

  <main class="content">
    {#if appStore.loading}
      <p class="loading">Synchronisation avec le moteur Rust...</p>
    {:else if activeTab === "channels"}
      <ChannelsTab />
    {:else if activeTab === "drops"}
      <DropsTab />
    {:else if activeTab === "stats"}
      <LogsStatsTab />
    {:else}
      <SettingsTab />
    {/if}
  </main>
</div>

{#if showAuthModal}
  <AuthModal onClose={() => (showAuthModal = false)} />
{/if}

<style>
  .layout {
    display: flex;
    flex-direction: column;
    height: 100%;
    padding: 12px 16px 14px;
    gap: 10px;
  }

  .topbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 10px 14px;
  }

  .brand-area {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .brand-area h1 {
    font-size: 16px;
    font-weight: 700;
  }

  .engine-dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
    background: var(--green);
  }

  .engine-dot.paused {
    background: var(--amber);
  }

  .pill {
    font-size: 12px;
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    color: var(--text);
  }

  .sock-pill {
    font-size: 11px;
    padding: 2px 7px;
    border-radius: 999px;
    background: var(--bg);
    border: 1px solid var(--border);
    color: var(--text-muted);
  }

  .sock-pill.sock-ok {
    border-color: var(--green);
    color: #86efac;
  }

  .right-area {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .ram-chip {
    font-family: Consolas, monospace;
    font-size: 12px;
    color: var(--text-muted);
    background: var(--bg);
    border: 1px solid var(--border);
    padding: 4px 8px;
    border-radius: 6px;
  }

  .user-box {
    display: flex;
    align-items: center;
    gap: 8px;
    background: var(--bg);
    border: 1px solid var(--border);
    padding: 3px 6px 3px 10px;
    border-radius: 6px;
  }

  .user-name {
    font-weight: 600;
    font-size: 13px;
  }

  .small {
    padding: 4px 8px;
    font-size: 12px;
  }

  .alert {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 8px 12px;
    border-radius: 6px;
    font-size: 13px;
  }

  .alert.warn {
    background: rgba(245, 158, 11, 0.14);
    border: 1px solid var(--amber);
    color: #fde68a;
  }

  .alert.err {
    background: rgba(239, 68, 68, 0.14);
    border: 1px solid var(--red);
    color: #fecaca;
  }

  .alert.ok {
    background: rgba(34, 197, 94, 0.14);
    border: 1px solid var(--green);
    color: #bbf7d0;
  }

  .nav-tabs {
    display: flex;
    gap: 6px;
    border-bottom: 1px solid var(--border);
    padding-bottom: 8px;
  }

  .nav-tabs button {
    background: transparent;
    border: 1px solid transparent;
    color: var(--text-muted);
    font-weight: 600;
    padding: 6px 12px;
  }

  .nav-tabs button:hover {
    color: var(--text);
  }

  .nav-tabs button.active {
    background: var(--surface);
    border-color: var(--accent);
    color: #fff;
  }

  .content {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .loading {
    color: var(--text-muted);
    padding: 20px;
  }
</style>
