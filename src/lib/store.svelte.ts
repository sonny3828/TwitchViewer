import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api } from "./api";
import { i18n } from "../i18n/index.svelte";
import type {
  AppSnapshot,
  LogEntry,
  MemoryMetrics,
  RadarAlert,
  RadarSnapshot,
} from "./types";

class AppStore {
  snapshot = $state<AppSnapshot | null>(null);
  radar = $state<RadarSnapshot | null>(null);
  loading = $state(true);
  error = $state<string | null>(null);
  toast = $state<string | null>(null);
  private unlisteners: UnlistenFn[] = [];
  private ramTimer: number | null = null;
  private toastTimer: number | null = null;
  private refreshQueued = false;
  private radarRefreshQueued = false;

  notify(message: string) {
    this.toast = message;
    if (this.toastTimer !== null) {
      window.clearTimeout(this.toastTimer);
    }
    this.toastTimer = window.setTimeout(() => {
      this.toast = null;
    }, 4000);
  }

  setError(err: unknown) {
    this.error = typeof err === "string" ? err : String(err);
  }

  clearError() {
    this.error = null;
  }

  async refresh() {
    try {
      const snap = await api.getFullSnapshot();
      this.snapshot = snap;
      i18n.setLanguage(snap.resolved_language);
      this.error = null;
    } catch (e) {
      this.setError(e);
    } finally {
      this.loading = false;
    }
  }

  private scheduleRefresh() {
    if (this.refreshQueued) return;
    this.refreshQueued = true;
    window.setTimeout(async () => {
      this.refreshQueued = false;
      await this.refresh();
    }, 150);
  }

  async refreshLogs() {
    if (!this.snapshot) return;
    try {
      this.snapshot.logs = await api.getLogs();
    } catch {
      // ignore transient error
    }
  }

  async refreshRadar() {
    try {
      this.radar = await api.getRadarSnapshot();
    } catch {
      // ignore transient error
    }
  }

  private scheduleRadarRefresh() {
    if (this.radarRefreshQueued) return;
    this.radarRefreshQueued = true;
    window.setTimeout(async () => {
      this.radarRefreshQueued = false;
      await this.refreshRadar();
    }, 180);
  }

  async init() {
    await this.refresh();
    await Promise.all([this.refreshLogs(), this.refreshRadar()]);

    this.unlisteners.push(
      await listen("tv://state-changed", () => {
        this.scheduleRefresh();
      }),
    );

    this.unlisteners.push(
      await listen("tv://radar-updated", () => {
        this.scheduleRadarRefresh();
      }),
    );

    this.unlisteners.push(
      await listen<{ alert: RadarAlert }>("tv://radar-alert", (ev) => {
        if (this.radar) {
          this.radar.alerts = [
            ev.payload.alert,
            ...this.radar.alerts.slice(0, 99),
          ];
        }
        if (this.snapshot) {
          this.snapshot.radar_summary.alerts_count = Math.min(
            100,
            this.snapshot.radar_summary.alerts_count + 1,
          );
        }
      }),
    );

    this.unlisteners.push(
      await listen<{ paused: boolean }>("tv://paused-changed", (ev) => {
        if (this.snapshot) {
          this.snapshot.paused = ev.payload.paused;
        }
      }),
    );

    this.unlisteners.push(
      await listen<{ entry: LogEntry }>("tv://log-added", (ev) => {
        if (this.snapshot) {
          this.snapshot.logs = [
            ...this.snapshot.logs.slice(-499),
            ev.payload.entry,
          ];
        }
      }),
    );

    this.unlisteners.push(
      await listen<{ memory: MemoryMetrics }>("tv://memory-updated", (ev) => {
        if (this.snapshot) {
          this.snapshot.memory = ev.payload.memory;
        }
      }),
    );

    this.ramTimer = window.setInterval(async () => {
      if (!this.snapshot) return;
      try {
        this.snapshot.memory = await api.getMemoryMetrics();
      } catch {
        // Ignore transient IPC error
      }
    }, 5000);
  }

  destroy() {
    for (const u of this.unlisteners) u();
    this.unlisteners = [];
    if (this.ramTimer !== null) {
      window.clearInterval(this.ramTimer);
      this.ramTimer = null;
    }
    if (this.toastTimer !== null) {
      window.clearTimeout(this.toastTimer);
      this.toastTimer = null;
    }
  }
}

export const appStore = new AppStore();
