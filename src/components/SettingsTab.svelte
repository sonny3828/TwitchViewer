<script lang="ts">
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import type {
    GiveawayConfig,
    SystemConfig,
    WatchingConfig,
  } from "../lib/types";

  const snapshot = $derived(appStore.snapshot);

  let newBlacklistItem = $state("");
  let simChannel = $state("twitch");
  let simCommand = $state("!giveaway");
  let simulating = $state(false);

  async function patchSystem(patch: Partial<SystemConfig>) {
    if (!snapshot) return;
    try {
      await api.updateSystemConfig({ ...snapshot.config.system, ...patch });
      await appStore.refresh();
      appStore.notify("Paramètres système enregistrés.");
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function patchWatching(patch: Partial<WatchingConfig>) {
    if (!snapshot) return;
    try {
      await api.updateWatchingConfig({ ...snapshot.config.watching, ...patch });
      appStore.notify("Paramètres 2 couches enregistrés.");
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function patchGiveaways(patch: Partial<GiveawayConfig>) {
    if (!snapshot) return;
    try {
      await api.updateGiveawayConfig({
        ...snapshot.config.giveaways,
        ...patch,
      });
      appStore.notify("Paramètres giveaways enregistrés.");
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function addBlacklistCmd() {
    if (!snapshot) return;
    const raw = newBlacklistItem.trim().toLowerCase();
    if (!raw) return;
    if (snapshot.config.giveaways.blacklist.includes(raw)) {
      newBlacklistItem = "";
      return;
    }
    await patchGiveaways({
      blacklist: [...snapshot.config.giveaways.blacklist, raw],
    });
    newBlacklistItem = "";
  }

  async function removeBlacklistCmd(cmd: string) {
    if (!snapshot) return;
    await patchGiveaways({
      blacklist: snapshot.config.giveaways.blacklist.filter((c) => c !== cmd),
    });
  }

  async function runGiveawaySimulation() {
    simulating = true;
    try {
      const msg = await api.simulateGiveawayDetection(simChannel, simCommand);
      appStore.notify(msg);
    } catch (e) {
      appStore.setError(e);
    } finally {
      simulating = false;
    }
  }

  async function exportConfig() {
    try {
      const path = await save({
        defaultPath: "twitchviewer-config.json",
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (path) {
        await api.exportConfigJson(path);
        appStore.notify(`Configuration exportée : ${path}`);
      }
    } catch (e) {
      appStore.setError(e);
    }
  }

  async function importConfig() {
    try {
      const path = await open({
        multiple: false,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (typeof path === "string") {
        await api.importConfigJson(path);
        await appStore.refresh();
        appStore.notify("Configuration JSON importée avec succès.");
      }
    } catch (e) {
      appStore.setError(e);
    }
  }
</script>

{#if snapshot}
  <section class="settings-tab">
    <!-- 1. Système -->
    <div class="card">
      <h2>Système &amp; System Tray</h2>
      <label class="toggle">
        <input
          type="checkbox"
          checked={snapshot.config.system.autostart}
          onchange={(e) => patchSystem({ autostart: e.currentTarget.checked })}
        />
        <span>Lancer TwitchViewer au démarrage de Windows</span>
      </label>
      <label class="toggle">
        <input
          type="checkbox"
          checked={snapshot.config.system.start_minimized_to_tray}
          onchange={(e) =>
            patchSystem({ start_minimized_to_tray: e.currentTarget.checked })}
        />
        <span>Démarrer minimisé dans le System Tray (0 Mo WebView au démarrage)</span>
      </label>
      <label class="toggle">
        <input
          type="checkbox"
          checked={snapshot.config.system.close_to_tray}
          onchange={(e) =>
            patchSystem({ close_to_tray: e.currentTarget.checked })}
        />
        <span>Cliquer sur la croix (X) détruit la WebView et laisse le moteur dans le System Tray</span>
      </label>
    </div>

    <!-- 2. Architecture 2 niveaux (Visionnage Actif + Présence Chat IRC) -->
    <div class="card">
      <h2>Architecture multi-chaînes à 2 niveaux &amp; Récolte</h2>
      <p class="sub">
        <strong>Couche 1 (Visionnage Actif — Spade)</strong> : plafonnée à 2 slots simultanés (limite serveur Twitch pour les points de chaîne, 1 campagne Drops active à la fois).<br />
        <strong>Couche 2 (Présence Chat IRC multiplexée)</strong> : rejoint <strong>toutes</strong> les chaînes en ligne activées sans limite de 2 slots pour accumuler le watchtime des bots tiers (StreamElements, Wizebot, Streamlabs…) et détecter les giveaways.
      </p>

      <div class="field-row">
        <label>
          <span>Couche 1 — Slots de visionnage actif (Spade, max 2)</span>
          <select
            value={String(snapshot.config.watching.max_active_watching_slots)}
            onchange={(e) =>
              patchWatching({
                max_active_watching_slots: Number(e.currentTarget.value) || 2,
              })}
          >
            <option value="2">2 slots simultanés (Recommandé — limite Twitch)</option>
            <option value="1">1 slot simultané</option>
          </select>
        </label>

        <label>
          <span>Rafraîchissement points hors ligne (secondes)</span>
          <input
            type="number"
            min="60"
            max="3600"
            value={snapshot.config.watching.offline_points_refresh_secs}
            onchange={(e) =>
              patchWatching({
                offline_points_refresh_secs: Math.max(
                  60,
                  Number(e.currentTarget.value) || 600,
                ),
              })}
          />
        </label>

        <label>
          <span>Polling secours statuts live (secondes)</span>
          <input
            type="number"
            min="30"
            max="600"
            value={snapshot.config.watching.live_status_fallback_poll_secs}
            onchange={(e) =>
              patchWatching({
                live_status_fallback_poll_secs: Math.max(
                  30,
                  Number(e.currentTarget.value) || 120,
                ),
              })}
          />
        </label>
      </div>

      <div class="toggle-grid">
        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.irc_chat_presence_enabled}
            onchange={(e) =>
              patchWatching({
                irc_chat_presence_enabled: e.currentTarget.checked,
              })}
          />
          <span>Couche 2 — Présence Chat IRC sur toutes les chaînes en ligne (watchtime bots tiers)</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.prioritize_active_drops}
            onchange={(e) =>
              patchWatching({
                prioritize_active_drops: e.currentTarget.checked,
              })}
          />
          <span>Prioriser 1 chaîne avec campagne Twitch Drops active</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.prioritize_watch_streaks}
            onchange={(e) =>
              patchWatching({
                prioritize_watch_streaks: e.currentTarget.checked,
              })}
          />
          <span>Priorité Watch Streak (prêt d'un slot 7 min par live pour valider +300/+450 pts)</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.auto_claim_bonus_chests}
            onchange={(e) =>
              patchWatching({
                auto_claim_bonus_chests: e.currentTarget.checked,
              })}
          />
          <span>Auto-claim des coffres bonus (+50 pts)</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.auto_claim_drops}
            onchange={(e) =>
              patchWatching({ auto_claim_drops: e.currentTarget.checked })}
          />
          <span>Auto-claim des Twitch Drops à 100 %</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.auto_join_raids}
            onchange={(e) =>
              patchWatching({ auto_join_raids: e.currentTarget.checked })}
          />
          <span>Participation automatique aux Raids</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.watching.auto_claim_moments}
            onchange={(e) =>
              patchWatching({ auto_claim_moments: e.currentTarget.checked })}
          />
          <span>Réclamation automatique des Moments</span>
        </label>
      </div>
    </div>

    <!-- 3. Giveaways & Notifications Windows -->
    <div class="card">
      <h2>Détection Giveaways (Chat IRC) &amp; Notifications Windows</h2>

      <div class="toggle-grid">
        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.giveaways.enabled}
            onchange={(e) =>
              patchGiveaways({ enabled: e.currentTarget.checked })}
          />
          <span>Activer la détection de giveaways (fenêtre glissante)</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.giveaways.auto_send_global}
            onchange={(e) =>
              patchGiveaways({ auto_send_global: e.currentTarget.checked })}
          />
          <span>Auto-envoyer la commande détectée (global — désactivé par défaut)</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.giveaways.windows_notifications}
            onchange={(e) =>
              patchGiveaways({
                windows_notifications: e.currentTarget.checked,
              })}
          />
          <span>Notifications Windows natives cliquables (ouvre twitch.tv/&lt;chaine&gt;)</span>
        </label>

        <label class="toggle">
          <input
            type="checkbox"
            checked={snapshot.config.giveaways.detect_exact_short_keywords}
            onchange={(e) =>
              patchGiveaways({
                detect_exact_short_keywords: e.currentTarget.checked,
              })}
          />
          <span>Avancé : détecter aussi des mots-clés courts répétés sans préfixe</span>
        </label>
      </div>

      <div class="field-row">
        <label>
          <span>Préfixe commande</span>
          <input
            type="text"
            maxlength="3"
            value={snapshot.config.giveaways.command_prefix}
            onchange={(e) =>
              patchGiveaways({
                command_prefix: e.currentTarget.value.trim() || "!",
              })}
          />
        </label>

        <label>
          <span>Seuil utilisateurs uniques (X)</span>
          <input
            type="number"
            min="2"
            max="100"
            value={snapshot.config.giveaways.min_unique_users}
            onchange={(e) =>
              patchGiveaways({
                min_unique_users: Math.max(2, Number(e.currentTarget.value) || 8),
              })}
          />
        </label>

        <label>
          <span>Fenêtre glissante (sec)</span>
          <input
            type="number"
            min="5"
            max="300"
            value={snapshot.config.giveaways.window_seconds}
            onchange={(e) =>
              patchGiveaways({
                window_seconds: Math.max(5, Number(e.currentTarget.value) || 45),
              })}
          />
        </label>

        <label>
          <span>Cooldown par commande (min)</span>
          <input
            type="number"
            min="1"
            max="180"
            value={snapshot.config.giveaways.cooldown_minutes}
            onchange={(e) =>
              patchGiveaways({
                cooldown_minutes: Math.max(1, Number(e.currentTarget.value) || 15),
              })}
          />
        </label>

        <label>
          <span>Jitter min (ms)</span>
          <input
            type="number"
            min="500"
            max="30000"
            step="500"
            value={snapshot.config.giveaways.jitter_min_ms}
            onchange={(e) =>
              patchGiveaways({
                jitter_min_ms: Math.max(500, Number(e.currentTarget.value) || 2000),
              })}
          />
        </label>

        <label>
          <span>Jitter max (ms)</span>
          <input
            type="number"
            min="500"
            max="60000"
            step="500"
            value={snapshot.config.giveaways.jitter_max_ms}
            onchange={(e) =>
              patchGiveaways({
                jitter_max_ms: Math.max(500, Number(e.currentTarget.value) || 7000),
              })}
          />
        </label>
      </div>

      <div class="sim-box">
        <span class="sub">
          <strong>Tester la détection &amp; la notification Windows</strong> (injecte {snapshot.config.giveaways.min_unique_users} utilisateurs uniques simulés dans le détecteur réel, respecte la blacklist, sans envoyer de message IRC) :
        </span>
        <div class="sim-row">
          <input type="text" placeholder="Chaîne" bind:value={simChannel} />
          <input type="text" placeholder="Commande ex: !giveaway" bind:value={simCommand} />
          <button
            class="primary"
            disabled={simulating}
            onclick={runGiveawaySimulation}
          >
            {simulating ? "Simulation..." : "Simuler détection + Notification"}
          </button>
        </div>
      </div>

      <div class="blacklist-block">
        <span class="sub">Blacklist des commandes ignorées ({snapshot.config.giveaways.blacklist.length})</span>
        <div class="bl-add">
          <input
            type="text"
            placeholder="Ajouter ex: !songrequest"
            bind:value={newBlacklistItem}
            onkeydown={(e) => e.key === "Enter" && addBlacklistCmd()}
          />
          <button onclick={addBlacklistCmd}>Ajouter</button>
        </div>
        <div class="tag-list">
          {#each snapshot.config.giveaways.blacklist as cmd (cmd)}
            <span class="tag-chip">
              {cmd}
              <button class="tag-x" onclick={() => removeBlacklistCmd(cmd)}>×</button>
            </span>
          {/each}
        </div>
      </div>
    </div>

    <!-- 4. Configuration JSON -->
    <div class="card">
      <h2>Import / Export de la configuration</h2>
      <p class="sub">
        Exporte ou importe toute la configuration (chaînes, priorités, réglages giveaways &amp; blacklist) au format JSON. Les identifiants OAuth stockés dans le Coffre Windows ne sont jamais inclus dans l'export.
      </p>
      <div class="btn-row">
        <button class="primary" onclick={exportConfig}>Exporter en JSON</button>
        <button onclick={importConfig}>Importer depuis JSON</button>
      </div>
    </div>
  </section>
{/if}

<style>
  .settings-tab {
    display: flex;
    flex-direction: column;
    gap: 14px;
    height: 100%;
    overflow-y: auto;
    padding-right: 4px;
  }

  .card {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .card h2 {
    font-size: 14px;
    font-weight: 700;
  }

  .sub {
    font-size: 12px;
    color: var(--text-muted);
  }

  .toggle {
    display: flex;
    align-items: center;
    gap: 8px;
    cursor: pointer;
    font-size: 13px;
  }

  .toggle-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
    gap: 8px;
  }

  .field-row {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(175px, 1fr));
    gap: 10px;
  }

  .field-row label {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--text-muted);
  }

  .field-row select {
    background: var(--bg);
    color: var(--text);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 6px 8px;
    font: inherit;
  }

  .sim-box {
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .sim-row {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }

  .sim-row input {
    width: 160px;
  }

  .blacklist-block {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin-top: 4px;
  }

  .bl-add {
    display: flex;
    gap: 6px;
    max-width: 340px;
  }

  .bl-add input {
    flex: 1;
  }

  .tag-list {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .tag-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 5px;
    padding: 3px 7px;
    font-family: Consolas, monospace;
    font-size: 12px;
  }

  .tag-x {
    background: none;
    border: none;
    padding: 0 2px;
    color: var(--text-muted);
    font-size: 13px;
  }

  .tag-x:hover {
    color: var(--red);
  }

  .btn-row {
    display: flex;
    gap: 8px;
  }
</style>
