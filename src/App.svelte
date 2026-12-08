<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { api } from "./lib/api";
  import {
    isTauri,
    setOnWebUnauthorized,
    webAuthStatus,
    webLogin,
    webLogout,
  } from "./lib/bridge";
  import { appStore } from "./lib/store.svelte";
  import { i18n, t } from "./i18n/index.svelte";
  import AuthModal from "./components/AuthModal.svelte";
  import ChannelsTab from "./components/ChannelsTab.svelte";
  import DropsTab from "./components/DropsTab.svelte";
  import RadarTab from "./components/RadarTab.svelte";
  import LogsStatsTab from "./components/LogsStatsTab.svelte";
  import SettingsTab from "./components/SettingsTab.svelte";
  import UpdateBanner from "./components/UpdateBanner.svelte";
  import ForcedUpdateModal from "./components/ForcedUpdateModal.svelte";
  import PatchNotesModal from "./components/PatchNotesModal.svelte";

  type TabId = "channels" | "drops" | "radar" | "stats" | "settings";

  let activeTab = $state<TabId>("channels");
  let showAuthModal = $state(false);

  // Remote Web UI authentication gate (always "authenticated" on native Desktop)
  let webAuthState = $state<"checking" | "login" | "authenticated">(
    isTauri ? "authenticated" : "checking",
  );
  let webPasswordInput = $state("");
  let webLoginBusy = $state(false);
  let webLoginError = $state<string | null>(null);

  const snapshot = $derived(appStore.snapshot);
  const updateInfo = $derived(appStore.updater?.update_info ?? null);
  const showForcedUpdate = $derived(Boolean(updateInfo && updateInfo.mandatory));
  const showUpdateBanner = $derived(
    Boolean(
      updateInfo && !updateInfo.mandatory && !appStore.updateBannerDismissed,
    ),
  );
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
      appStore.notify(t("app.toast.logged_out"));
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function handleWebLogin(e: Event) {
    e.preventDefault();
    webLoginError = null;
    if (!webPasswordInput.trim()) {
      webLoginError = t("webui.login.err_empty");
      return;
    }
    webLoginBusy = true;
    try {
      const res = await webLogin(webPasswordInput.trim());
      i18n.setLanguage(res.language);
      webPasswordInput = "";
      webAuthState = "authenticated";
      await appStore.init();
    } catch (err) {
      const msg = String(err);
      webLoginError =
        msg === "Invalid password" ? t("webui.login.err_invalid") : msg;
    } finally {
      webLoginBusy = false;
    }
  }

  async function handleWebLogout() {
    appStore.destroy();
    appStore.snapshot = null;
    appStore.radar = null;
    await webLogout();
    webAuthState = "login";
  }

  onMount(async () => {
    if (isTauri) {
      await appStore.init();
      return;
    }

    setOnWebUnauthorized(() => {
      appStore.destroy();
      appStore.snapshot = null;
      webAuthState = "login";
    });

    try {
      const status = await webAuthStatus();
      i18n.setLanguage(status.language);
      if (status.authenticated) {
        webAuthState = "authenticated";
        await appStore.init();
      } else {
        webAuthState = "login";
      }
    } catch {
      webAuthState = "login";
    }
  });

  onDestroy(() => {
    setOnWebUnauthorized(null);
    appStore.destroy();
  });
</script>

{#if !isTauri && webAuthState === "checking"}
  <div class="web-gate">
    <div class="web-gate-card">
      <div class="web-gate-brand">
        <span class="engine-dot"></span>
        <h1>TwitchViewer</h1>
      </div>
      <p class="loading">{t("app.loading")}</p>
    </div>
  </div>
{:else if !isTauri && webAuthState === "login"}
  <div class="web-gate">
    <form class="web-gate-card" onsubmit={handleWebLogin}>
      <div class="web-gate-head">
        <div class="web-gate-brand">
          <span class="engine-dot"></span>
          <h1>TwitchViewer</h1>
        </div>
        <div class="lang-switch">
          <button
            type="button"
            class="small"
            class:active-lang={i18n.lang === "en"}
            onclick={() => i18n.setLanguage("en")}
          >
            EN
          </button>
          <button
            type="button"
            class="small"
            class:active-lang={i18n.lang === "fr"}
            onclick={() => i18n.setLanguage("fr")}
          >
            FR
          </button>
        </div>
      </div>

      <p class="web-gate-sub">{t("webui.login.subtitle")}</p>

      <label class="web-gate-field">
        <span>{t("webui.login.password_label")}</span>
        <input
          type="password"
          autocomplete="current-password"
          placeholder={t("webui.login.password_ph")}
          bind:value={webPasswordInput}
          disabled={webLoginBusy}
        />
      </label>

      {#if webLoginError}
        <div class="alert err">{webLoginError}</div>
      {/if}

      <button type="submit" class="primary web-gate-submit" disabled={webLoginBusy}>
        {webLoginBusy ? t("webui.login.submitting") : t("webui.login.submit")}
      </button>

      <p class="web-gate-hint">{t("webui.login.hint")}</p>
    </form>
  </div>
{:else}
<div class="layout">
  <header class="topbar">
    <div class="brand-area">
      <span class="engine-dot" class:paused={snapshot?.paused}></span>
      <h1>TwitchViewer</h1>

      {#if snapshot}
        <span class="pill">
          {snapshot.paused
            ? t("app.paused")
            : t("app.status.summary", {
                watching: watchingCount,
                chats: ircChatsCount,
                chatWord:
                  ircChatsCount === 1
                    ? t("app.status.chat_one")
                    : t("app.status.chat_other"),
              })}
        </span>
        <span
          class="sock-pill"
          class:sock-ok={snapshot.hermes_connected}
          title={t("app.tooltip.hermes")}
        >
          Hermes
        </span>
        <span
          class="sock-pill"
          class:sock-ok={snapshot.irc_connected}
          title={t("app.tooltip.irc")}
        >
          IRC
        </span>
      {/if}
    </div>

    <div class="right-area">
      {#if snapshot}
        <span class="ram-chip" title={t("app.tooltip.ram")}>
          {t("app.ram_unit", { mb: snapshot.memory.working_set_mb.toFixed(1) })}
        </span>

        <button class="primary" onclick={togglePause}>
          {snapshot.paused ? `▶ ${t("app.btn.resume")}` : `⏸ ${t("app.btn.pause")}`}
        </button>

        {#if snapshot.auth.authenticated}
          <div class="user-box">
            <span class="user-name">{snapshot.auth.login}</span>
            <button class="small" onclick={handleLogout}>
              {t("app.btn.logout")}
            </button>
          </div>
        {:else}
          <button class="primary" onclick={() => (showAuthModal = true)}>
            {t("app.btn.login")}
          </button>
        {/if}

        {#if !isTauri}
          <button
            class="small web-lock-btn"
            title={t("webui.tooltip.lock")}
            onclick={handleWebLogout}
          >
            🔒 {t("webui.btn.lock")}
          </button>
        {/if}
      {/if}
    </div>
  </header>

  {#if showUpdateBanner && updateInfo}
    <UpdateBanner info={updateInfo} />
  {/if}

  {#if snapshot?.auth.token_expired}
    <div class="alert warn">
      <span>{t("app.alert.token_expired")}</span>
      <button class="primary small" onclick={() => (showAuthModal = true)}>
        {t("app.btn.reconnect")}
      </button>
    </div>
  {/if}

  {#if snapshot?.auth.authenticated && snapshot.config.giveaways.auto_send_global && !snapshot.auth.has_chat_edit}
    <div class="alert warn">
      <span>{t("app.alert.missing_chat_edit")}</span>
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
      {t("app.tab.channels", { count: snapshot?.config.channels.length ?? 0 })}
    </button>
    <button
      class:active={activeTab === "drops"}
      onclick={() => (activeTab = "drops")}
    >
      {t("app.tab.drops", {
        count: new Set([
          ...(snapshot?.drops ?? []).map(
            (d) => d.campaign_id || d.campaign_name || d.drop_id,
          ),
          ...(snapshot?.active_campaigns ?? [])
            .map((c) => c.id || c.name)
            .filter(Boolean),
        ]).size,
      })}
    </button>
    <button
      class:active={activeTab === "radar"}
      onclick={() => (activeTab = "radar")}
    >
      {t("app.tab.radar", {
        count: snapshot?.radar_summary.alerts_count ?? 0,
      })}
    </button>
    <button
      class:active={activeTab === "stats"}
      onclick={() => (activeTab = "stats")}
    >
      {t("app.tab.stats")}
    </button>
    <button
      class:active={activeTab === "settings"}
      onclick={() => (activeTab = "settings")}
    >
      {t("app.tab.settings")}
    </button>
  </nav>

  <main class="content">
    {#if appStore.loading}
      <p class="loading">{t("app.loading")}</p>
    {:else if activeTab === "channels"}
      <ChannelsTab />
    {:else if activeTab === "drops"}
      <DropsTab />
    {:else if activeTab === "radar"}
      <RadarTab />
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

{#if appStore.patchNotesModal && !showForcedUpdate}
  <PatchNotesModal
    payload={appStore.patchNotesModal.payload}
    isPostUpdate={appStore.patchNotesModal.isPostUpdate}
    onClose={() => appStore.closePatchNotes()}
  />
{/if}

{#if showForcedUpdate && updateInfo}
  <ForcedUpdateModal info={updateInfo} />
{/if}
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

  .web-gate {
    min-height: 100dvh;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 20px;
    background: var(--bg);
  }

  .web-gate-card {
    width: 100%;
    max-width: 420px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 22px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.45);
  }

  .web-gate-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
  }

  .web-gate-brand {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .web-gate-brand h1 {
    font-size: 18px;
    font-weight: 700;
  }

  .lang-switch {
    display: flex;
    gap: 4px;
  }

  .lang-switch button.active-lang {
    border-color: var(--accent);
    background: rgba(145, 70, 255, 0.2);
    color: #fff;
  }

  .web-gate-sub {
    font-size: 13px;
    color: var(--text-muted);
  }

  .web-gate-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12px;
    color: var(--text-muted);
  }

  .web-gate-field input {
    width: 100%;
    padding: 9px 11px;
  }

  .web-gate-submit {
    width: 100%;
    padding: 9px 14px;
  }

  .web-gate-hint {
    font-size: 11px;
    color: var(--text-muted);
    line-height: 1.45;
  }

  .web-lock-btn {
    border-color: var(--border);
    color: var(--text-muted);
  }

  .web-lock-btn:hover {
    color: var(--text);
  }

  @media (max-width: 720px) {
    .layout {
      height: auto;
      min-height: 100dvh;
      padding: 10px;
      gap: 8px;
    }

    .topbar {
      padding: 10px;
    }

    .right-area {
      width: 100%;
      justify-content: flex-start;
    }

    .nav-tabs {
      overflow-x: auto;
      flex-wrap: nowrap;
      -webkit-overflow-scrolling: touch;
      scrollbar-width: thin;
      padding-bottom: 6px;
    }

    .nav-tabs button {
      flex-shrink: 0;
      white-space: nowrap;
      padding: 6px 10px;
      font-size: 13px;
    }

    .content {
      min-height: auto;
    }
  }
</style>
