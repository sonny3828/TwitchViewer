<script lang="ts">
  import { onDestroy } from "svelte";
  import { bridgeCopyText, bridgeOpenUrl as openUrl } from "../lib/bridge";
  import { api } from "../lib/api";
  import { appStore } from "../lib/store.svelte";
  import { t } from "../i18n/index.svelte";
  import type { DeviceCodeStart } from "../lib/types";

  interface Props {
    onClose: () => void;
  }

  let { onClose }: Props = $props();
  const isLinuxHost = $derived(
    (appStore.snapshot?.platform ?? "windows") !== "windows",
  );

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
      deviceStatus = t("auth.device.waiting");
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
          const user = res.summary.login ?? "Twitch";
          deviceStatus = t("auth.device.connected", { user });
          await appStore.refresh();
          appStore.notify(t("auth.device.connected", { user }));
          onClose();
        } else if (res.status === "expired") {
          localError = t("auth.device.expired");
          deviceData = null;
        } else if (res.status === "denied") {
          localError = t("auth.device.denied");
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
      await bridgeCopyText(deviceData.user_code);
      appStore.notify(t("auth.device.copied"));
    } catch {
      // ignore clipboard errors
    }
  }

  async function submitManualToken() {
    localError = null;
    localSuccess = null;
    if (!manualToken.trim()) {
      localError = t("auth.manual.empty");
      return;
    }
    busy = true;
    try {
      const summary = await api.importTwitchOauthToken(manualToken.trim());
      await appStore.refresh();
      const user = summary.login ?? "Twitch";
      localSuccess = t("auth.manual.success", { user });
      appStore.notify(t("auth.device.connected", { user }));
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
      <h2>{t("auth.title")}</h2>
      <button class="ghost" onclick={onClose}>✕</button>
    </div>

    <div class="tabs">
      <button
        class:active={tab === "device"}
        onclick={() => {
          tab = "device";
          localError = null;
        }}
      >
        {t("auth.tab.device")}
      </button>
      <button
        class:active={tab === "manual"}
        onclick={() => {
          tab = "manual";
          localError = null;
        }}
      >
        {t("auth.tab.manual")}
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
          {isLinuxHost ? t("auth.device.desc_linux") : t("auth.device.desc")}
        </p>

        {#if !deviceData}
          <details class="advanced">
            <summary>{t("auth.device.advanced")}</summary>
            <div class="adv-body">
              <input
                type="text"
                placeholder={t("auth.device.custom_placeholder")}
                bind:value={customClientId}
              />
              <span class="hint">{t("auth.device.custom_hint")}</span>
            </div>
          </details>

          <button class="primary" disabled={busy} onclick={startDeviceFlow}>
            {busy ? t("auth.device.btn_generating") : t("auth.device.btn_generate")}
          </button>
        {:else}
          <div class="code-box">
            <span class="code">{deviceData.user_code}</span>
            <div class="code-actions">
              <button onclick={copyCode}>{t("auth.device.copy")}</button>
              <button class="primary" onclick={openActivatePage}>
                {t("auth.device.open_activate")}
              </button>
            </div>
            <p class="poll-status">{deviceStatus}</p>
          </div>
        {/if}
      </div>
    {:else}
      <div class="body">
        <p class="desc">{t("auth.manual.desc")}</p>

        <ol class="steps-box">
          <li>{t("auth.manual.step1")}</li>
          <li>{t("auth.manual.step2")}</li>
          <li>{t("auth.manual.step3")}</li>
        </ol>

        <input
          type="password"
          placeholder={t("auth.manual.placeholder")}
          bind:value={manualToken}
          onkeydown={(e) => e.key === "Enter" && submitManualToken()}
        />
        <button class="primary" disabled={busy} onclick={submitManualToken}>
          {busy
            ? t("auth.manual.btn_validating")
            : isLinuxHost
              ? t("auth.manual.btn_submit_linux")
              : t("auth.manual.btn_submit")}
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
