<script lang="ts">
  import { onMount } from "svelte";
  import { bridgeOpenUrl as openUrl } from "../lib/bridge";
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import { t } from "../i18n/index.svelte";
  import RadarImportModal from "./RadarImportModal.svelte";
  import type {
    GiveawayConfidence,
    RadarCategoryConfig,
    TwitchCategorySuggestion,
  } from "../lib/types";

  type SubTab = "alerts" | "categories" | "lists";

  const radar = $derived(appStore.radar);
  const isWindowsDesktop = $derived(
    (appStore.snapshot?.platform ?? "windows") === "windows" &&
      !appStore.snapshot?.is_headless,
  );

  let subTab = $state<SubTab>("alerts");
  let showSettings = $state(false);
  let showImportModal = $state(false);
  let scanning = $state(false);

  // Settings form state synced when panel opens
  let maxOnlineInput = $state(150);
  let winNotifsInput = $state(true);

  // Category editor state
  let showCatEditor = $state(false);
  let editingCatId = $state("");
  let catSearchQuery = $state("");
  let catSearching = $state(false);
  let catSuggestions = $state<TwitchCategorySuggestion[]>([]);
  let catSearchEmpty = $state(false);
  let catName = $state("");
  let catDisplayName = $state("");
  let catGameId = $state<string | null>(null);
  let catEnabled = $state(true);
  let catLangMode = $state<"all" | "fr" | "en" | "fr_en" | "custom">("all");
  let catLangCustom = $state("");
  let catMinViewers = $state(5);
  let catMaxViewers = $state(0);
  let catTitleKeywords = $state("");
  let catMaxChannels = $state(50);

  // Lists & Tags state
  let selectedTag = $state("__all__");
  let listSearch = $state("");
  let onlineOnly = $state(false);
  let visibleLimit = $state(100);
  let renameMode = $state(false);
  let renameValue = $state("");

  onMount(() => {
    appStore.refreshRadar();
  });

  function openSettingsPanel() {
    if (radar) {
      maxOnlineInput = radar.config.max_online_channels;
      winNotifsInput = radar.config.windows_notifications;
    }
    showSettings = !showSettings;
  }

  async function toggleRadarEnabled() {
    if (!radar) return;
    try {
      await api.setRadarEnabled(!radar.config.enabled);
      await appStore.refreshRadar();
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function saveRadarLimits() {
    try {
      await api.updateRadarSettings(
        Math.max(10, Math.min(300, Number(maxOnlineInput) || 150)),
        winNotifsInput,
      );
      await appStore.refreshRadar();
      appStore.notify(t("radar.settings.saved"));
      showSettings = false;
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function triggerManualScan() {
    scanning = true;
    try {
      await api.refreshRadarNow();
      window.setTimeout(() => appStore.refreshRadar(), 900);
    } catch (e) {
      appStore.setError(e);
    } finally {
      scanning = false;
    }
  }

  async function openTwitchChannel(login: string) {
    try {
      await openUrl(`https://twitch.tv/${login}`);
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function handleIgnoreWord(word: string) {
    try {
      const cleaned = await api.ignoreRadarWord(word);
      appStore.notify(t("radar.alerts.word_ignored", { word: cleaned }));
      await appStore.refresh();
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function handleClearAlerts() {
    try {
      await api.clearRadarAlerts();
      await appStore.refreshRadar();
      appStore.notify(t("radar.alerts.cleared"));
    } catch (e) {
      appStore.setError(e);
    }
  }

  function confidenceLabel(c: GiveawayConfidence): string {
    switch (c) {
      case "command":
        return t("radar.conf.command");
      case "mod_boost":
        return t("radar.conf.mod_boost");
      case "priority_keyword":
        return t("radar.conf.priority_keyword");
      default:
        return t("radar.conf.plain_word");
    }
  }

  function formatTime(iso: string): string {
    try {
      return new Date(iso).toLocaleTimeString([], {
        hour: "2-digit",
        minute: "2-digit",
        second: "2-digit",
      });
    } catch {
      return iso;
    }
  }

  // ---------- Categories ----------

  function openNewCategory() {
    editingCatId = "";
    catSearchQuery = "";
    catSuggestions = [];
    catSearchEmpty = false;
    catName = "";
    catDisplayName = "";
    catGameId = null;
    catEnabled = true;
    catLangMode = "all";
    catLangCustom = "";
    catMinViewers = 5;
    catMaxViewers = 0;
    catTitleKeywords = "";
    catMaxChannels = 50;
    showCatEditor = true;
  }

  function openEditCategory(cat: RadarCategoryConfig) {
    editingCatId = cat.id;
    catSearchQuery = cat.display_name;
    catSuggestions = [];
    catSearchEmpty = false;
    catName = cat.name;
    catDisplayName = cat.display_name;
    catGameId = cat.game_id;
    catEnabled = cat.enabled;
    const upper = cat.languages.map((l) => l.toUpperCase());
    if (upper.length === 0) {
      catLangMode = "all";
      catLangCustom = "";
    } else if (upper.length === 1 && upper[0] === "FR") {
      catLangMode = "fr";
      catLangCustom = "";
    } else if (upper.length === 1 && upper[0] === "EN") {
      catLangMode = "en";
      catLangCustom = "";
    } else if (
      upper.length === 2 &&
      upper.includes("FR") &&
      upper.includes("EN")
    ) {
      catLangMode = "fr_en";
      catLangCustom = "";
    } else {
      catLangMode = "custom";
      catLangCustom = upper.join(",");
    }
    catMinViewers = cat.min_viewers;
    catMaxViewers = cat.max_viewers;
    catTitleKeywords = cat.title_keywords.join(", ");
    catMaxChannels = cat.max_channels;
    showCatEditor = true;
  }

  async function searchCategories() {
    const q = catSearchQuery.trim();
    if (!q) return;
    catSearching = true;
    catSearchEmpty = false;
    try {
      const res = await api.searchRadarCategories(q);
      catSuggestions = res;
      catSearchEmpty = res.length === 0;
      if (res.length === 1) {
        selectSuggestion(res[0]);
      }
    } catch (e) {
      appStore.setError(e);
    } finally {
      catSearching = false;
    }
  }

  function selectSuggestion(s: TwitchCategorySuggestion) {
    catName = s.name;
    catDisplayName = s.display_name;
    catGameId = s.id || null;
    catSearchQuery = s.display_name;
    catSuggestions = [];
    catSearchEmpty = false;
  }

  async function saveCategory() {
    const effectiveName = (catName || catSearchQuery).trim();
    if (!effectiveName) return;

    let languages: string[] = [];
    if (catLangMode === "fr") languages = ["FR"];
    else if (catLangMode === "en") languages = ["EN"];
    else if (catLangMode === "fr_en") languages = ["FR", "EN"];
    else if (catLangMode === "custom") {
      languages = catLangCustom
        .split(/[,;\s]+/)
        .map((s) => s.trim().toUpperCase())
        .filter(Boolean);
    }

    const title_keywords = catTitleKeywords
      .split(",")
      .map((s) => s.trim())
      .filter(Boolean);

    const payload: RadarCategoryConfig = {
      id: editingCatId,
      game_id: catGameId,
      name: effectiveName,
      display_name: (catDisplayName || effectiveName).trim(),
      enabled: catEnabled,
      languages,
      min_viewers: Math.max(0, Number(catMinViewers) || 0),
      max_viewers: Math.max(0, Number(catMaxViewers) || 0),
      title_keywords,
      max_channels: Math.max(1, Math.min(150, Number(catMaxChannels) || 50)),
    };

    try {
      const saved = await api.upsertRadarCategory(payload);
      await appStore.refreshRadar();
      showCatEditor = false;
      appStore.notify(t("radar.cat.saved", { name: saved.display_name }));
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function toggleCategory(cat: RadarCategoryConfig) {
    try {
      await api.upsertRadarCategory({ ...cat, enabled: !cat.enabled });
      await appStore.refreshRadar();
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function deleteCategory(catId: string) {
    try {
      await api.removeRadarCategory(catId);
      await appStore.refreshRadar();
      appStore.notify(t("radar.cat.removed"));
    } catch (e) {
      appStore.setError(e);
    }
  }

  // ---------- Lists & Tags ----------

  const tagStats = $derived.by(() => {
    const channels = radar?.config.channels ?? [];
    const liveMap = radar?.live_channels ?? {};
    const counts = new Map<string, { total: number; live: number }>();
    let allLive = 0;

    for (const ch of channels) {
      const isLive = Boolean(liveMap[ch.login]?.is_live);
      if (isLive) allLive += 1;
      for (const tg of ch.tags) {
        const cur = counts.get(tg) ?? { total: 0, live: 0 };
        cur.total += 1;
        if (isLive) cur.live += 1;
        counts.set(tg, cur);
      }
    }

    const tags = Array.from(counts.entries())
      .sort((a, b) => a[0].localeCompare(b[0]))
      .map(([name, stat]) => ({ name, ...stat }));

    return { allTotal: channels.length, allLive, tags };
  });

  const filteredListChannels = $derived.by(() => {
    const channels = radar?.config.channels ?? [];
    const liveMap = radar?.live_channels ?? {};
    const q = listSearch.trim().toLowerCase();

    const matched = channels.filter((ch) => {
      if (selectedTag !== "__all__") {
        if (!ch.tags.some((tg) => tg.toLowerCase() === selectedTag.toLowerCase())) {
          return false;
        }
      }
      if (q && !ch.login.toLowerCase().includes(q)) {
        return false;
      }
      if (onlineOnly && !liveMap[ch.login]?.is_live) {
        return false;
      }
      return true;
    });

    // Sort live & listening channels first, then alphabetically
    matched.sort((a, b) => {
      const la = liveMap[a.login];
      const lb = liveMap[b.login];
      const scoreA = (la?.joined_irc ? 2 : 0) + (la?.is_live ? 1 : 0);
      const scoreB = (lb?.joined_irc ? 2 : 0) + (lb?.is_live ? 1 : 0);
      if (scoreA !== scoreB) return scoreB - scoreA;
      return a.login.localeCompare(b.login);
    });

    return matched;
  });

  const visibleListChannels = $derived(
    filteredListChannels.slice(0, visibleLimit),
  );

  async function runBulkAction(
    action:
      | "enable_all"
      | "disable_all"
      | "rename_tag"
      | "delete_tag_only"
      | "delete_channels",
    newTag?: string,
  ) {
    if (action === "delete_channels") {
      const msg =
        selectedTag === "__all__"
          ? t("radar.lists.confirm_delete_all")
          : t("radar.lists.confirm_delete_channels", { tag: selectedTag });
      if (!window.confirm(msg)) return;
    }
    try {
      const count = await api.bulkRadarTagAction(selectedTag, action, newTag);
      if (action === "rename_tag" && newTag) {
        selectedTag = newTag.trim();
        renameMode = false;
      } else if (action === "delete_tag_only" || action === "delete_channels") {
        selectedTag = "__all__";
      }
      await appStore.refreshRadar();
      appStore.notify(t("radar.lists.bulk_done", { count }));
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function toggleChannel(login: string, enabled: boolean) {
    try {
      await api.toggleRadarChannel(login, enabled);
      await appStore.refreshRadar();
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function deleteChannel(login: string) {
    try {
      await api.removeRadarChannel(login);
      await appStore.refreshRadar();
    } catch (e) {
      appStore.setError(e);
    }
  }
</script>

<section class="radar-tab">
  <!-- Status Header -->
  <div class="radar-head">
    <div class="head-left">
      <div class="title-row">
        <span class="dot" class:on={radar?.config.enabled}></span>
        <h2>{t("radar.title")}</h2>
        {#if radar}
          <span class="pill">
            {t("radar.status.summary", {
              listening: radar.listening_count,
              alerts: radar.alerts.length,
            })}
          </span>
          <span class="sock-chip" class:sock-ok={radar.active_sockets > 0}>
            {radar.active_sockets === 1
              ? t("radar.status.sockets_one", { count: radar.active_sockets })
              : t("radar.status.sockets_other", { count: radar.active_sockets })}
          </span>
        {/if}
      </div>
      <p class="sub">{t("radar.subtitle")}</p>
    </div>

    <div class="head-actions">
      <button
        class="small"
        disabled={scanning || !radar?.config.enabled}
        onclick={triggerManualScan}
      >
        ⟳ {t("radar.btn.refresh")}
      </button>
      <button class="small" onclick={openSettingsPanel}>
        ⚙ {t("radar.btn.settings")}
      </button>
      <button
        class:primary={!radar?.config.enabled}
        class:btn-on={radar?.config.enabled}
        onclick={toggleRadarEnabled}
      >
        {radar?.config.enabled ? `● ${t("radar.toggle.on")}` : `○ ${t("radar.toggle.off")}`}
      </button>
    </div>
  </div>

  <!-- Collapsible Radar Limits Settings -->
  {#if showSettings && radar}
    <div class="settings-drawer">
      <label class="inline-field">
        <span>{t("radar.settings.max_online")}</span>
        <input
          type="number"
          min="10"
          max="300"
          bind:value={maxOnlineInput}
        />
      </label>

      {#if isWindowsDesktop}
        <label class="toggle">
          <input type="checkbox" bind:checked={winNotifsInput} />
          <span>{t("radar.settings.win_notifs")}</span>
        </label>
      {/if}

      <div class="drawer-actions">
        <button class="small" onclick={() => (showSettings = false)}>
          {t("radar.cat.cancel")}
        </button>
        <button class="primary small" onclick={saveRadarLimits}>
          {t("radar.cat.save")}
        </button>
      </div>
    </div>
  {/if}

  <!-- 3 Clean Sub-views -->
  <div class="subtabs">
    <button
      class:active={subTab === "alerts"}
      onclick={() => (subTab = "alerts")}
    >
      {t("radar.subtab.alerts", { count: radar?.alerts.length ?? 0 })}
    </button>
    <button
      class:active={subTab === "categories"}
      onclick={() => (subTab = "categories")}
    >
      {t("radar.subtab.categories", {
        count: radar?.config.categories.length ?? 0,
      })}
    </button>
    <button
      class:active={subTab === "lists"}
      onclick={() => (subTab = "lists")}
    >
      {t("radar.subtab.lists", { count: radar?.config.channels.length ?? 0 })}
    </button>
  </div>

  <!-- Sub-view 1: Persistent Recent Alerts Feed -->
  {#if subTab === "alerts"}
    <div class="panel">
      {#if (radar?.alerts.length ?? 0) > 0}
        <div class="panel-bar">
          <span></span>
          <button class="small" onclick={handleClearAlerts}>
            {t("radar.alerts.clear")}
          </button>
        </div>

        <div class="alerts-list">
          {#each radar?.alerts ?? [] as alert (alert.id)}
            <article class="alert-card">
              <div class="alert-main">
                <div class="alert-top">
                  <strong class="ch-name">{alert.channel_login}</strong>
                  <code class="cmd-badge">{alert.command}</code>
                  <span class="conf-badge conf-{alert.confidence}">
                    {confidenceLabel(alert.confidence)}
                  </span>
                  <span class="src-badge">{alert.source_label}</span>
                  <span class="meta">
                    {t("radar.alerts.users", { count: alert.unique_users })}
                  </span>
                  {#if alert.viewer_count !== null}
                    <span class="meta">
                      · {t("radar.alerts.viewers", { count: alert.viewer_count })}
                    </span>
                  {/if}
                  <span class="time">{formatTime(alert.timestamp)}</span>
                </div>
                {#if alert.stream_title}
                  <p class="stream-title" title={alert.stream_title}>
                    {alert.stream_title}
                  </p>
                {/if}
              </div>

              <div class="alert-actions">
                <button
                  class="primary small"
                  onclick={() => openTwitchChannel(alert.channel_login)}
                >
                  {t("radar.alerts.open_twitch")} ↗
                </button>
                <button
                  class="small"
                  onclick={() => handleIgnoreWord(alert.command)}
                >
                  {t("radar.alerts.ignore_word")}
                </button>
              </div>
            </article>
          {/each}
        </div>
      {:else}
        <div class="empty">{t("radar.alerts.empty")}</div>
      {/if}
    </div>
  {:else if subTab === "categories"}
    <!-- Sub-view 2: Auto Categories -->
    <div class="panel">
      <div class="panel-bar">
        <span></span>
        <button class="primary small" onclick={openNewCategory}>
          {t("radar.cat.add_btn")}
        </button>
      </div>

      {#if showCatEditor}
        <div class="cat-editor">
          <h3>
            {editingCatId ? t("radar.cat.edit_title") : t("radar.cat.add_title")}
          </h3>

          <div class="search-row">
            <input
              type="text"
              placeholder={t("radar.cat.search_placeholder")}
              bind:value={catSearchQuery}
              onkeydown={(e) => e.key === "Enter" && searchCategories()}
            />
            <button
              type="button"
              disabled={catSearching || !catSearchQuery.trim()}
              onclick={searchCategories}
            >
              {catSearching
                ? t("radar.cat.searching")
                : t("radar.cat.search_btn")}
            </button>
          </div>

          {#if catSuggestions.length > 0}
            <div class="suggestions">
              {#each catSuggestions as s (s.id || s.name)}
                <button
                  type="button"
                  class="suggestion-item"
                  onclick={() => selectSuggestion(s)}
                >
                  <strong>{s.display_name}</strong>
                  {#if s.id}<span class="meta">#{s.id}</span>{/if}
                </button>
              {/each}
            </div>
          {:else if catSearchEmpty}
            <p class="sub">{t("radar.cat.no_results")}</p>
          {/if}

          {#if catName}
            <div class="selected-cat">
              {t("radar.cat.selected_label")}: <strong>{catDisplayName}</strong>
            </div>
          {/if}

          <div class="cat-grid">
            <label class="field">
              <span>{t("radar.cat.lang_label")}</span>
              <select bind:value={catLangMode}>
                <option value="all">{t("radar.cat.lang_all")}</option>
                <option value="fr">FR</option>
                <option value="en">EN</option>
                <option value="fr_en">FR + EN</option>
                <option value="custom">{t("radar.cat.lang_custom")}</option>
              </select>
            </label>

            {#if catLangMode === "custom"}
              <label class="field">
                <span>{t("radar.cat.lang_custom")}</span>
                <input type="text" placeholder="fr,en,es" bind:value={catLangCustom} />
              </label>
            {/if}

            <label class="field">
              <span>{t("radar.cat.min_viewers")}</span>
              <input type="number" min="0" bind:value={catMinViewers} />
            </label>

            <label class="field">
              <span>{t("radar.cat.max_viewers")}</span>
              <input type="number" min="0" bind:value={catMaxViewers} />
            </label>

            <label class="field">
              <span>{t("radar.cat.max_channels")}</span>
              <input type="number" min="1" max="150" bind:value={catMaxChannels} />
            </label>
          </div>

          <label class="field">
            <span>{t("radar.cat.title_keywords")}</span>
            <input
              type="text"
              placeholder={t("radar.cat.title_keywords_ph")}
              bind:value={catTitleKeywords}
            />
          </label>

          <div class="editor-foot">
            <button type="button" onclick={() => (showCatEditor = false)}>
              {t("radar.cat.cancel")}
            </button>
            <button
              type="button"
              class="primary"
              disabled={!(catName || catSearchQuery).trim()}
              onclick={saveCategory}
            >
              {t("radar.cat.save")}
            </button>
          </div>
        </div>
      {/if}

      {#if (radar?.config.categories.length ?? 0) > 0}
        <div class="cat-list">
          {#each radar?.config.categories ?? [] as cat (cat.id)}
            {@const rt = radar?.category_runtime[cat.id]}
            <div class="cat-row" class:disabled={!cat.enabled}>
              <label class="toggle">
                <input
                  type="checkbox"
                  checked={cat.enabled}
                  onchange={() => toggleCategory(cat)}
                />
              </label>
              <div class="cat-info">
                <div class="cat-title-row">
                  <strong>{cat.display_name}</strong>
                  {#if cat.title_keywords.length > 0}
                    <span class="kw-chip">
                      {cat.title_keywords.join(", ")}
                    </span>
                  {/if}
                </div>
                <span class="sub">
                  {t("radar.cat.summary", {
                    langs:
                      cat.languages.length > 0
                        ? cat.languages.join("/")
                        : t("radar.cat.lang_all"),
                    joined: rt?.joined_live_count ?? 0,
                    matched: rt?.matched_live_count ?? 0,
                    min: cat.min_viewers,
                    max:
                      cat.max_viewers > 0
                        ? String(cat.max_viewers)
                        : t("radar.cat.unlimited"),
                  })}
                </span>
                {#if rt?.last_error}
                  <span class="err-inline">{rt.last_error}</span>
                {/if}
              </div>
              <div class="cat-actions">
                <button class="small" onclick={() => openEditCategory(cat)}>
                  {t("radar.cat.edit")}
                </button>
                <button
                  class="small danger"
                  onclick={() => deleteCategory(cat.id)}
                >
                  {t("radar.cat.remove")}
                </button>
              </div>
            </div>
          {/each}
        </div>
      {:else if !showCatEditor}
        <div class="empty">{t("radar.cat.empty")}</div>
      {/if}
    </div>
  {:else}
    <!-- Sub-view 3: Personal Lists & Tags -->
    <div class="panel">
      <!-- Tag filter bar -->
      <div class="tag-bar">
        <button
          class="tag-tab"
          class:active={selectedTag === "__all__"}
          onclick={() => {
            selectedTag = "__all__";
            visibleLimit = 100;
            renameMode = false;
          }}
        >
          {t("radar.lists.all_tag", {
            live: tagStats.allLive,
            total: tagStats.allTotal,
          })}
        </button>

        {#each tagStats.tags as tg (tg.name)}
          <button
            class="tag-tab"
            class:active={selectedTag === tg.name}
            onclick={() => {
              selectedTag = tg.name;
              visibleLimit = 100;
              renameMode = false;
            }}
          >
            {t("radar.lists.tag_pill", {
              tag: tg.name,
              live: tg.live,
              total: tg.total,
            })}
          </button>
        {/each}
      </div>

      <!-- Search + Online filter + Import button -->
      <div class="list-toolbar">
        <input
          type="text"
          class="search-input"
          placeholder={t("radar.lists.search_ph")}
          bind:value={listSearch}
        />
        <label class="toggle">
          <input type="checkbox" bind:checked={onlineOnly} />
          <span>{t("radar.lists.online_only")}</span>
        </label>
        <button
          class="primary small"
          onclick={() => (showImportModal = true)}
        >
          + {t("radar.lists.import_btn")}
        </button>
      </div>

      <!-- Bulk actions on active tag -->
      {#if filteredListChannels.length > 0 || selectedTag !== "__all__"}
        <div class="bulk-bar">
          <button class="small" onclick={() => runBulkAction("enable_all")}>
            {t("radar.lists.enable_all")}
          </button>
          <button class="small" onclick={() => runBulkAction("disable_all")}>
            {t("radar.lists.disable_all")}
          </button>

          {#if selectedTag !== "__all__"}
            {#if renameMode}
              <input
                type="text"
                class="rename-input"
                placeholder={t("radar.lists.rename_prompt")}
                bind:value={renameValue}
                onkeydown={(e) =>
                  e.key === "Enter" &&
                  renameValue.trim() &&
                  runBulkAction("rename_tag", renameValue.trim())}
              />
              <button
                class="primary small"
                disabled={!renameValue.trim()}
                onclick={() => runBulkAction("rename_tag", renameValue.trim())}
              >
                OK
              </button>
              <button class="small" onclick={() => (renameMode = false)}>
                ✕
              </button>
            {:else}
              <button
                class="small"
                onclick={() => {
                  renameValue = selectedTag;
                  renameMode = true;
                }}
              >
                {t("radar.lists.rename_tag")}
              </button>
            {/if}
            <button
              class="small"
              onclick={() => runBulkAction("delete_tag_only")}
            >
              {t("radar.lists.delete_tag")}
            </button>
          {/if}

          <button
            class="small danger"
            onclick={() => runBulkAction("delete_channels")}
          >
            {t("radar.lists.delete_channels")}
          </button>
        </div>
      {/if}

      <!-- Channels table (paginated slice for 300+ smoothness) -->
      {#if visibleListChannels.length > 0}
        <div class="radar-list">
          {#each visibleListChannels as ch (ch.login)}
            {@const live = radar?.live_channels[ch.login]}
            <div class="radar-ch-row" class:disabled={!ch.enabled}>
              <input
                type="checkbox"
                checked={ch.enabled}
                onchange={(e) => toggleChannel(ch.login, e.currentTarget.checked)}
              />
              <span
                class="state-badge"
                class:listening={live?.joined_irc}
                class:live={live?.is_live && !live?.joined_irc}
              >
                {#if live?.joined_irc}
                  {t("radar.lists.badge_listening")}
                {:else if live?.is_live}
                  {t("radar.lists.badge_live")}
                {:else}
                  {t("radar.lists.badge_offline")}
                {/if}
              </span>
              <button
                class="link-name"
                onclick={() => openTwitchChannel(ch.login)}
              >
                {live?.display_name ?? ch.login}
              </button>
              <div class="ch-tags">
                {#each ch.tags as tg (tg)}
                  <span class="mini-tag">{tg}</span>
                {/each}
              </div>
              <span class="ch-title" title={live?.title ?? ""}>
                {#if live?.is_live}
                  {live.game_name ? `[${live.game_name}] ` : ""}{live.title ?? ""}
                {/if}
              </span>
              {#if live?.is_live && live.viewer_count !== null}
                <span class="meta viewers">{live.viewer_count}</span>
              {/if}
              <button
                class="small danger"
                onclick={() => deleteChannel(ch.login)}
                title={t("radar.lists.remove")}
              >
                ×
              </button>
            </div>
          {/each}
        </div>

        {#if filteredListChannels.length > visibleLimit}
          <div class="more-bar">
            <span class="sub">
              {t("radar.lists.showing", {
                shown: visibleListChannels.length,
                total: filteredListChannels.length,
              })}
            </span>
            <button
              class="small"
              onclick={() => (visibleLimit += 100)}
            >
              {t("radar.lists.show_more")}
            </button>
          </div>
        {/if}
      {:else}
        <div class="empty">{t("radar.lists.empty")}</div>
      {/if}
    </div>
  {/if}
</section>

{#if showImportModal}
  <RadarImportModal
    onClose={() => (showImportModal = false)}
    onImported={() => {
      visibleLimit = 100;
    }}
  />
{/if}

<style>
  .radar-tab {
    display: flex;
    flex-direction: column;
    gap: 10px;
    height: 100%;
    min-height: 0;
  }

  .radar-head {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 12px 14px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .head-left {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .title-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .title-row h2 {
    font-size: 14px;
    font-weight: 700;
  }

  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--text-muted);
  }

  .dot.on {
    background: #22c55e;
    box-shadow: 0 0 8px rgba(34, 197, 94, 0.65);
  }

  .pill {
    font-size: 12px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    padding: 2px 9px;
    border-radius: 999px;
    color: var(--text);
  }

  .sock-chip {
    font-size: 11px;
    color: var(--text-muted);
    background: var(--surface-2);
    border: 1px solid var(--border);
    padding: 2px 8px;
    border-radius: 999px;
  }

  .sock-chip.sock-ok {
    color: #86efac;
    border-color: rgba(34, 197, 94, 0.45);
  }

  .head-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .btn-on {
    background: rgba(34, 197, 94, 0.16);
    border-color: rgba(34, 197, 94, 0.5);
    color: #86efac;
  }

  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }

  .settings-drawer {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 10px 14px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    flex-wrap: wrap;
  }

  .inline-field {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: var(--text-muted);
  }

  .inline-field input {
    width: 78px;
  }

  .drawer-actions {
    display: flex;
    gap: 6px;
  }

  .subtabs {
    display: flex;
    gap: 6px;
    border-bottom: 1px solid var(--border);
    padding-bottom: 6px;
  }

  .subtabs button {
    background: transparent;
    border: 1px solid transparent;
    color: var(--text-muted);
    font-size: 12px;
    padding: 5px 10px;
  }

  .subtabs button.active {
    background: var(--surface);
    border-color: var(--border);
    color: var(--text);
    font-weight: 600;
  }

  .panel {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
    overflow: hidden;
  }

  .panel-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .alerts-list,
  .cat-list,
  .radar-list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding-right: 4px;
  }

  .alert-card {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 10px 12px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .alert-main {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .alert-top {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 12px;
  }

  .ch-name {
    font-size: 13px;
    color: var(--text);
  }

  .cmd-badge {
    background: rgba(145, 71, 255, 0.22);
    border: 1px solid rgba(145, 71, 255, 0.55);
    color: #e9d5ff;
    padding: 1px 7px;
    border-radius: 5px;
    font-size: 12px;
    font-weight: 600;
  }

  .conf-badge {
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    color: var(--text-muted);
  }

  .conf-mod_boost {
    background: rgba(34, 197, 94, 0.16);
    border-color: rgba(34, 197, 94, 0.45);
    color: #86efac;
  }

  .conf-priority_keyword {
    background: rgba(245, 158, 11, 0.16);
    border-color: rgba(245, 158, 11, 0.45);
    color: #fcd34d;
  }

  .src-badge {
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 4px;
    background: rgba(59, 130, 246, 0.15);
    border: 1px solid rgba(59, 130, 246, 0.4);
    color: #93c5fd;
  }

  .meta {
    font-size: 11px;
    color: var(--text-muted);
  }

  .time {
    font-size: 11px;
    color: var(--text-muted);
    margin-left: auto;
  }

  .stream-title {
    font-size: 12px;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .alert-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  /* Categories */
  .cat-editor {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .cat-editor h3 {
    font-size: 13px;
    font-weight: 700;
  }

  .search-row {
    display: flex;
    gap: 8px;
  }

  .search-row input {
    flex: 1;
  }

  .suggestions {
    display: flex;
    flex-direction: column;
    gap: 4px;
    max-height: 150px;
    overflow-y: auto;
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 4px;
    background: var(--surface-2);
  }

  .suggestion-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    text-align: left;
    background: transparent;
    border: none;
    padding: 5px 8px;
    font-size: 12px;
  }

  .suggestion-item:hover {
    background: rgba(145, 71, 255, 0.2);
  }

  .selected-cat {
    font-size: 12px;
    color: #86efac;
  }

  .cat-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(170px, 1fr));
    gap: 8px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-muted);
  }

  .editor-foot {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }

  .cat-row {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 10px 12px;
    display: flex;
    align-items: center;
    gap: 10px;
  }

  .cat-row.disabled,
  .radar-ch-row.disabled {
    opacity: 0.55;
  }

  .cat-info {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .cat-title-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    font-size: 13px;
  }

  .kw-chip {
    font-size: 11px;
    color: #fcd34d;
    background: rgba(245, 158, 11, 0.14);
    border: 1px solid rgba(245, 158, 11, 0.35);
    padding: 1px 6px;
    border-radius: 4px;
  }

  .err-inline {
    font-size: 11px;
    color: #fca5a5;
  }

  .cat-actions {
    display: flex;
    gap: 6px;
  }

  /* Personal Lists & Tags */
  .tag-bar {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }

  .tag-tab {
    font-size: 12px;
    padding: 4px 10px;
    border-radius: 999px;
    background: var(--surface);
    border: 1px solid var(--border);
    color: var(--text-muted);
  }

  .tag-tab.active {
    background: rgba(145, 71, 255, 0.22);
    border-color: rgba(145, 71, 255, 0.6);
    color: var(--text);
    font-weight: 600;
  }

  .list-toolbar {
    display: flex;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }

  .search-input {
    flex: 1;
    min-width: 180px;
  }

  .bulk-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .rename-input {
    width: 150px;
    padding: 3px 8px;
    font-size: 12px;
  }

  .radar-ch-row {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 6px 10px;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
  }

  .state-badge {
    font-size: 10px;
    font-weight: 700;
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--surface-2);
    color: var(--text-muted);
    min-width: 66px;
    text-align: center;
  }

  .state-badge.listening {
    background: rgba(34, 197, 94, 0.18);
    color: #86efac;
  }

  .state-badge.live {
    background: rgba(239, 68, 68, 0.18);
    color: #fca5a5;
  }

  .link-name {
    background: transparent;
    border: none;
    padding: 0;
    color: var(--text);
    font-weight: 600;
    font-size: 12px;
    cursor: pointer;
  }

  .link-name:hover {
    text-decoration: underline;
    color: #c4b5fd;
  }

  .ch-tags {
    display: flex;
    gap: 4px;
  }

  .mini-tag {
    font-size: 10px;
    background: var(--surface-2);
    border: 1px solid var(--border);
    padding: 0 5px;
    border-radius: 4px;
    color: var(--text-muted);
  }

  .ch-title {
    flex: 1;
    min-width: 0;
    color: var(--text-muted);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .viewers {
    min-width: 38px;
    text-align: right;
  }

  .more-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 4px 2px;
  }

  .toggle {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    cursor: pointer;
  }

  .empty {
    background: var(--surface);
    border: 1px dashed var(--border);
    border-radius: 8px;
    padding: 28px 16px;
    text-align: center;
    font-size: 13px;
    color: var(--text-muted);
  }
</style>
