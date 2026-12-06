<script lang="ts">
  import { onDestroy } from "svelte";
  import { openUrl } from "@tauri-apps/plugin-opener";
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import type { DeviceCodeStart } from "../lib/types";

  interface Props {
    onClose: () => void;
  }

  let { onClose }: Props = $props();

  let tab = $state<"device" | "manual">("device");
  let deviceData = $state<DeviceCodeStart | null>(null);
  let deviceStatus = $state<string>("");
  let customClientId = $state("");
  let busy = $state(false);
  let manualToken = $state("");
  let localError = $state<string | null>(null);
  let localSuccess = $state<string | null>(null);
  let pollTimer: number | null = null;

  function stopPolling() {
    if (pollTimer !== null) {
      window.clearTimeout(pollTimer);
      pollTimer = null;
    }
  }

  async function startDeviceFlow() {
    stopPolling();
    localError = null;
    localSuccess = null;
    busy = true;
    try {
      const overrideId = customClientId.trim() || undefined;
      deviceData = await api.startTwitchDeviceFlow(overrideId);
      deviceStatus = "En attente de validation sur twitch.tv/activate...";
      scheduleNextPoll(deviceData.interval * 1000);
    } catch (e) {
      localError = String(e);
    } finally {
      busy = false;
    }
  }

  function scheduleNextPoll(delayMs: number) {
    stopPolling();
    pollTimer = window.setTimeout(async () => {
      if (!deviceData) return;
      try {
        const res = await api.pollTwitchDeviceFlow(
          deviceData.device_code,
          deviceData.client_id,
        );
        if (res.status === "pending") {
          scheduleNextPoll(deviceData.interval * 1000);
        } else if (res.status === "slow_down") {
          scheduleNextPoll((deviceData.interval + 3) * 1000);
        } else if (res.status === "authorized") {
          deviceStatus = `Connecté en tant que ${res.summary.login ?? "Twitch"} !`;
          await appStore.refresh();
          appStore.notify(`Connecté en tant que ${res.summary.login ?? "Twitch"}`);
          onClose();
        } else if (res.status === "expired") {
          localError = "Le code d'activation a expiré. Relance une demande.";
          deviceData = null;
        } else if (res.status === "denied") {
          localError = "Autorisation refusée sur Twitch.";
          deviceData = null;
        }
      } catch (e) {
        localError = String(e);
      }
    }, delayMs);
  }

  async function openActivatePage() {
    if (!deviceData) return;
    try {
      await openUrl(deviceData.verification_uri);
    } catch (e) {
      localError = String(e);
    }
  }

  async function copyCode() {
    if (!deviceData) return;
    try {
      await navigator.clipboard.writeText(deviceData.user_code);
      appStore.notify("Code copié dans le presse-papiers.");
    } catch {
      // ignore clipboard errors
    }
  }

  async function submitManualToken() {
    localError = null;
    localSuccess = null;
    if (!manualToken.trim()) {
      localError = "Colle ton cookie auth-token ou ton token OAuth avant de valider.";
      return;
    }
    busy = true;
    try {
      const summary = await api.importTwitchOauthToken(manualToken.trim());
      await appStore.refresh();
      const user = summary.login ?? "Twitch";
      localSuccess = `Connecté avec succès en tant que ${user} !`;
      appStore.notify(`Connecté en tant que ${user}`);
      window.setTimeout(() => onClose(), 550);
    } catch (e) {
      localError = String(e);
    } finally {
      busy = false;
    }
  }

  onDestroy(() => {
    stopPolling();
  });
</script>

<div class="backdrop" role="dialog" aria-modal="true">
  <div class="modal">
    <div class="modal-header">
      <h2>Connexion au compte Twitch</h2>
      <button class="ghost" onclick={onClose}>✕</button>
    </div>

    <div class="tabs">
      <button class:active={tab === "device"} onclick={() => { tab = "device"; localError = null; }}>
        Device Code (Recommandé)
      </button>
      <button class:active={tab === "manual"} onclick={() => { tab = "manual"; localError = null; }}>
        Cookie auth-token / Token
      </button>
    </div>

    {#if localError}
      <div class="err">{localError}</div>
    {/if}
    {#if localSuccess}
      <div class="ok">{localSuccess}</div>
    {/if}

    {#if tab === "device"}
      <div class="body">
        <p class="desc">
          Connexion officielle sur <code>twitch.tv/activate</code> — aucun mot de passe saisi ni stocké. Le token est chiffré dans le Gestionnaire d'identifiants Windows et compatible GQL (Points/Drops), Spade, Hermes et IRC.
        </p>

        {#if !deviceData}
          <details class="advanced">
            <summary>Option avancée : utiliser un Client-ID personnalisé</summary>
            <div class="adv-body">
              <input
                type="text"
                placeholder="Laisser vide pour le Client-ID TV officiel Twitch"
                bind:value={customClientId}
              />
              <span class="hint">
                Par défaut : Client-ID TV Twitch officiel compatible Device Flow + GQL + Drops + IRC.
              </span>
            </div>
          </details>

          <button class="primary" disabled={busy} onclick={startDeviceFlow}>
            {busy ? "Génération du code..." : "Générer un code d'activation Twitch"}
          </button>
        {:else}
          <div class="code-box">
            <span class="code">{deviceData.user_code}</span>
            <div class="code-actions">
              <button onclick={copyCode}>Copier le code</button>
              <button class="primary" onclick={openActivatePage}>
                Ouvrir twitch.tv/activate
              </button>
            </div>
            <p class="poll-status">{deviceStatus}</p>
          </div>
        {/if}
      </div>
    {:else}
      <div class="body">
        <p class="desc">
          Plan B garanti : colle directement la valeur de ton cookie <code>auth-token</code> de <code>twitch.tv</code> (avec ou sans préfixe <code>oauth:</code>). Il sera automatiquement associé au Client-ID Web officiel de Twitch pour GQL, Spade, Hermes et IRC.
        </p>

        <ol class="steps-box">
          <li>
            Ouvre <strong>twitch.tv</strong> (connecté à ton compte) puis appuie sur <strong>F12</strong>.
          </li>
          <li>
            Va dans l'onglet <strong>Application</strong> (Chrome/Edge) ou <strong>Stockage</strong> (Firefox) → <strong>Cookies</strong> → <code>https://www.twitch.tv</code>.
          </li>
          <li>
            Double-clique sur la valeur du cookie <code>auth-token</code>, copie-la et colle-la ci-dessous.
          </li>
        </ol>

        <input
          type="password"
          placeholder="Coller le cookie auth-token (ou oauth:...)"
          bind:value={manualToken}
          onkeydown={(e) => e.key === "Enter" && submitManualToken()}
        />
        <button class="primary" disabled={busy} onclick={submitManualToken}>
          {busy ? "Validation sur Twitch..." : "Valider et enregistrer dans le Coffre Windows"}
        </button>
      </div>
    {/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.72);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: 100;
    padding: 16px;
  }

  .modal {
    width: 100%;
    max-width: 500px;
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 18px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .modal-header h2 {
    font-size: 16px;
  }

  .ghost {
    padding: 4px 9px;
    background: transparent;
  }

  .tabs {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 8px;
  }

  .tabs button.active {
    border-color: var(--accent);
    background: rgba(145, 70, 255, 0.16);
    color: #fff;
  }

  .body {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .desc {
    font-size: 13px;
    color: var(--text-muted);
  }

  .advanced {
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 8px 10px;
    font-size: 12px;
  }

  .advanced summary {
    cursor: pointer;
    color: var(--text-muted);
  }

  .adv-body {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin-top: 8px;
  }

  .hint {
    font-size: 11px;
    color: var(--text-muted);
  }

  .steps-box {
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 6px;
    padding: 10px 12px 10px 28px;
    font-size: 12px;
    color: var(--text);
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .code-box {
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 16px;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
  }

  .code {
    font-family: Consolas, monospace;
    font-size: 28px;
    font-weight: 700;
    letter-spacing: 4px;
    color: var(--accent-hover);
  }

  .code-actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    justify-content: center;
  }

  .poll-status {
    font-size: 12px;
    color: var(--text-muted);
  }

  .err {
    background: rgba(239, 68, 68, 0.14);
    border: 1px solid var(--red);
    color: #fecaca;
    padding: 8px 10px;
    border-radius: 6px;
    font-size: 13px;
  }

  .ok {
    background: rgba(34, 197, 94, 0.14);
    border: 1px solid var(--green);
    color: #bbf7d0;
    padding: 8px 10px;
    border-radius: 6px;
    font-size: 13px;
  }
</style>
