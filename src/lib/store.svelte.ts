import { bridgeListen as listen, type UnlistenFn } from "./bridge";
import { api } from "./api";
import { i18n } from "../i18n/index.svelte";
import type {
  AppSnapshot,
  LogEntry,
  MemoryMetrics,
  PatchNotesPayload,
  RadarAlert,
  RadarSnapshot,
  UpdateInfo,
  UpdateProgressPayload,
  UpdaterStatusSnapshot,
} from "./types";

class AppStore {
  snapshot = $state<AppSnapshot | null>(null);
  radar = $state<RadarSnapshot | null>(null);
  updater = $state<UpdaterStatusSnapshot | null>(null);
  updateProgress = $state<UpdateProgressPayload | null>(null);
  updateBannerDismissed = $state(false);
  patchNotesModal = $state<{
    payload: PatchNotesPayload;
    isPostUpdate: boolean;
  } | null>(null);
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

  async refreshUpdater() {
    try {
      const status = await api.getUpdaterStatus();
      this.updater = status;
      if (
        status.pending_whats_new &&
        !this.patchNotesModal &&
        !(status.update_info && status.update_info.mandatory)
      ) {
        this.patchNotesModal = {
          payload: status.pending_whats_new,
          isPostUpdate: true,
        };
      }
    } catch {
      // ignore transient error
    }
  }

  openPatchNotes(payload: PatchNotesPayload, isPostUpdate = false) {
    this.patchNotesModal = { payload, isPostUpdate };
  }

  async closePatchNotes() {
    const wasPostUpdate = this.patchNotesModal?.isPostUpdate ?? false;
    this.patchNotesModal = null;
    if (wasPostUpdate) {
      try {
        await api.acknowledgeWhatsNew();
        if (this.updater) {
          this.updater.pending_whats_new = null;
        }
      } catch {
        // ignore transient error
      }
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
    this.destroy();
    if (!this.snapshot) {
      this.loading = true;
    }
    await this.refresh();
    await Promise.all([
      this.refreshLogs(),
      this.refreshRadar(),
      this.refreshUpdater(),
    ]);

    this.unlisteners.push(
      await listen("tv://state-changed", () => {
        this.scheduleRefresh();
      }),
    );

    this.unlisteners.push(
      await listen<{ info: UpdateInfo }>("tv://update-available", (ev) => {
        if (this.updater) {
          this.updater = {
            ...this.updater,
            update_info: ev.payload.info,
          };
        } else {
          this.refreshUpdater();
        }
        if (ev.payload.info.mandatory) {
          this.updateBannerDismissed = false;
        }
      }),
    );

    this.unlisteners.push(
      await listen<UpdateProgressPayload>("tv://update-progress", (ev) => {
        this.updateProgress = ev.payload;
        if (this.updater) {
          this.updater.update_in_progress = ev.payload.stage !== "error";
        }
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
