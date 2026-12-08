import { invoke as tauriInvoke } from "@tauri-apps/api/core";
import {
  listen as tauriListen,
  type UnlistenFn,
} from "@tauri-apps/api/event";
import { openUrl as tauriOpenUrl } from "@tauri-apps/plugin-opener";

export type { UnlistenFn };

export interface BridgeEvent<T> {
  event: string;
  payload: T;
}

/**
 * True when running inside the native Tauri Desktop WebView;
 * false when running inside an external PC/mobile browser via `--web-ui`.
 */
export const isTauri: boolean =
  typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

type ListenerCallback = (ev: BridgeEvent<unknown>) => void;

const sseListeners = new Map<string, Set<ListenerCallback>>();
let eventSource: EventSource | null = null;
let sseReconnectTimer: number | null = null;
let sseHasConnectedOnce = false;
let onWebUnauthorized: (() => void) | null = null;

export function setOnWebUnauthorized(cb: (() => void) | null): void {
  onWebUnauthorized = cb;
}

function totalSseListenerCount(): number {
  let count = 0;
  for (const set of sseListeners.values()) {
    count += set.size;
  }
  return count;
}

function dispatchSseEvent(eventName: string, payload: unknown): void {
  const set = sseListeners.get(eventName);
  if (!set || set.size === 0) return;
  for (const cb of Array.from(set)) {
    try {
      cb({ event: eventName, payload });
    } catch {
      // Keep other listeners running if one handler throws
    }
  }
}

export function closeWebEventStream(): void {
  if (sseReconnectTimer !== null) {
    window.clearTimeout(sseReconnectTimer);
    sseReconnectTimer = null;
  }
  if (eventSource) {
    eventSource.close();
    eventSource = null;
  }
  sseHasConnectedOnce = false;
}

function ensureWebEventStream(): void {
  if (isTauri || eventSource || totalSseListenerCount() === 0) return;

  const es = new EventSource("/api/events");
  eventSource = es;

  es.onopen = () => {
    const wasReconnect = sseHasConnectedOnce;
    sseHasConnectedOnce = true;
    if (wasReconnect) {
      // Re-hydrate UI state after any temporary disconnect/sleep
      dispatchSseEvent("tv://state-changed", null);
      dispatchSseEvent("tv://radar-updated", null);
    }
  };

  es.onmessage = (msg) => {
    if (!msg.data) return;
    try {
      const parsed = JSON.parse(msg.data) as {
        event?: string;
        payload?: unknown;
      };
      if (parsed && typeof parsed.event === "string") {
        dispatchSseEvent(parsed.event, parsed.payload);
      }
    } catch {
      // Ignore malformed frames
    }
  };

  es.onerror = () => {
    if (es.readyState === EventSource.CLOSED) {
      if (eventSource === es) {
        eventSource = null;
      }
      // Check if session expired (401) or if transient network drop
      void webAuthStatus()
        .then((status) => {
          if (!status.authenticated) {
            closeWebEventStream();
            onWebUnauthorized?.();
          } else if (totalSseListenerCount() > 0 && !sseReconnectTimer) {
            sseReconnectTimer = window.setTimeout(() => {
              sseReconnectTimer = null;
              ensureWebEventStream();
            }, 3000);
          }
        })
        .catch(() => {
          if (totalSseListenerCount() > 0 && !sseReconnectTimer) {
            sseReconnectTimer = window.setTimeout(() => {
              sseReconnectTimer = null;
              ensureWebEventStream();
            }, 4000);
          }
        });
    }
  };
}

/**
 * Universal IPC invoke:
 * - Tauri Desktop -> native `@tauri-apps/api/core` `invoke`
 * - Remote Web UI -> authenticated `POST /api/invoke`
 */
export async function bridgeInvoke<T>(
  cmd: string,
  args?: Record<string, unknown>,
): Promise<T> {
  if (isTauri) {
    return tauriInvoke<T>(cmd, args);
  }

  const res = await fetch("/api/invoke", {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ cmd, args: args ?? {} }),
  });

  if (res.status === 401) {
    closeWebEventStream();
    onWebUnauthorized?.();
    throw "Unauthorized";
  }

  let body: { ok?: boolean; data?: T; error?: string } | null = null;
  try {
    body = (await res.json()) as { ok?: boolean; data?: T; error?: string };
  } catch {
    throw `HTTP ${res.status}`;
  }

  if (!res.ok || body?.ok === false) {
    throw body?.error || `HTTP ${res.status}`;
  }

  return body?.data as T;
}

/**
 * Universal real-time backend event listener:
 * - Tauri Desktop -> native `@tauri-apps/api/event` `listen`
 * - Remote Web UI -> shared SSE stream `GET /api/events` with auto-reconnect
 */
export async function bridgeListen<T>(
  event: string,
  handler: (ev: BridgeEvent<T>) => void,
): Promise<UnlistenFn> {
  if (isTauri) {
    return tauriListen<T>(event, (ev) =>
      handler({ event: ev.event, payload: ev.payload }),
    );
  }

  let set = sseListeners.get(event);
  if (!set) {
    set = new Set();
    sseListeners.set(event, set);
  }
  const wrapped = handler as ListenerCallback;
  set.add(wrapped);
  ensureWebEventStream();

  return () => {
    const current = sseListeners.get(event);
    if (current) {
      current.delete(wrapped);
      if (current.size === 0) {
        sseListeners.delete(event);
      }
    }
    if (totalSseListenerCount() === 0) {
      closeWebEventStream();
    }
  };
}

/**
 * Universal external URL opener:
 * - Tauri Desktop -> native `@tauri-apps/plugin-opener` `openUrl`
 * - Remote Web UI -> `window.open(..., "_blank", "noopener,noreferrer")`
 */
export async function bridgeOpenUrl(url: string): Promise<void> {
  if (isTauri) {
    await tauriOpenUrl(url);
    return;
  }
  const opened = window.open(url, "_blank", "noopener,noreferrer");
  if (!opened) {
    // Fallback if popup blocker intercepted inside an async handler
    const a = document.createElement("a");
    a.href = url;
    a.target = "_blank";
    a.rel = "noopener noreferrer";
    a.click();
  }
}

/**
 * Clipboard copy helper that works both in Tauri/HTTPS and over plain HTTP (`http://<vps-ip>:8787`).
 */
export async function bridgeCopyText(text: string): Promise<void> {
  if (
    typeof navigator !== "undefined" &&
    navigator.clipboard &&
    typeof navigator.clipboard.writeText === "function"
  ) {
    try {
      await navigator.clipboard.writeText(text);
      return;
    } catch {
      // Fall through to legacy textarea copy (e.g. non-HTTPS VPS origin)
    }
  }
  const ta = document.createElement("textarea");
  ta.value = text;
  ta.setAttribute("readonly", "");
  ta.style.position = "fixed";
  ta.style.opacity = "0";
  ta.style.left = "-9999px";
  document.body.appendChild(ta);
  ta.select();
  const ok = document.execCommand("copy");
  document.body.removeChild(ta);
  if (!ok) {
    throw "Clipboard copy failed";
  }
}

/**
 * Browser file picker returning file name and UTF-8 text content (used when `!isTauri`).
 */
export function bridgePickTextFile(
  accept = ".txt,.csv,.list,.json,text/plain,application/json",
): Promise<{ name: string; content: string } | null> {
  return new Promise((resolve, reject) => {
    const input = document.createElement("input");
    input.type = "file";
    input.accept = accept;
    input.style.display = "none";

    let settled = false;
    const cleanup = () => {
      input.remove();
    };
    const finish = (result: { name: string; content: string } | null) => {
      if (settled) return;
      settled = true;
      cleanup();
      resolve(result);
    };

    input.addEventListener("change", async () => {
      const file = input.files?.[0];
      if (!file) {
        finish(null);
        return;
      }
      try {
        const content = await file.text();
        finish({ name: file.name, content });
      } catch (e) {
        if (!settled) {
          settled = true;
          cleanup();
          reject(e);
        }
      }
    });

    input.addEventListener("cancel", () => finish(null));

    document.body.appendChild(input);
    input.click();
  });
}

/**
 * Triggers a browser file download from an in-memory text string (used when `!isTauri`).
 */
export function bridgeDownloadTextFile(
  filename: string,
  content: string,
  mimeType = "application/json;charset=utf-8",
): void {
  const blob = new Blob([content], { type: mimeType });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  a.style.display = "none";
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/**
 * Infers a clean Radar tag from an uploaded filename stem (matching Rust `infer_tag_from_filename`).
 */
export function inferTagFromFilename(fileName: string): string | null {
  const base = fileName.split(/[\\/]/).pop() ?? "";
  const dotIdx = base.lastIndexOf(".");
  const stem = (dotIdx > 0 ? base.slice(0, dotIdx) : base).trim();
  if (!stem) return null;
  const cleaned = stem.replace(/[_-]+/g, " ").replace(/\s+/g, " ").trim();
  if (!cleaned) return null;
  return cleaned.slice(0, 32);
}

export interface WebAuthStatus {
  authenticated: boolean;
  language: "en" | "fr";
}

export async function webAuthStatus(): Promise<WebAuthStatus> {
  const res = await fetch("/api/auth/status", {
    method: "GET",
    credentials: "same-origin",
    cache: "no-store",
  });
  if (!res.ok) {
    return { authenticated: false, language: "en" };
  }
  const data = (await res.json()) as Partial<WebAuthStatus>;
  return {
    authenticated: Boolean(data.authenticated),
    language: data.language === "fr" ? "fr" : "en",
  };
}

export async function webLogin(
  password: string,
): Promise<{ ok: boolean; language: "en" | "fr" }> {
  const res = await fetch("/api/login", {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ password }),
  });
  const data = (await res.json().catch(() => ({}))) as {
    ok?: boolean;
    error?: string;
    language?: string;
  };
  if (!res.ok || !data.ok) {
    throw data.error || `HTTP ${res.status}`;
  }
  return {
    ok: true,
    language: data.language === "fr" ? "fr" : "en",
  };
}

export async function webLogout(): Promise<void> {
  closeWebEventStream();
  try {
    await fetch("/api/logout", {
      method: "POST",
      credentials: "same-origin",
    });
  } catch {
    // Ignore network errors on logout
  }
}

export async function webChangePassword(
  currentPassword: string,
  newPassword: string,
): Promise<void> {
  const res = await fetch("/api/auth/password", {
    method: "POST",
    credentials: "same-origin",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({
      current_password: currentPassword,
      new_password: newPassword,
    }),
  });
  if (res.status === 401) {
    closeWebEventStream();
    onWebUnauthorized?.();
    throw "Unauthorized";
  }
  const data = (await res.json().catch(() => ({}))) as {
    ok?: boolean;
    error?: string;
  };
  if (!res.ok || !data.ok) {
    throw data.error || `HTTP ${res.status}`;
  }
}

/**
 * After a headless `--web-ui` in-app self-update swaps the binary and restarts the server,
 * waits briefly for the new server to come back online and reloads the page to load the new bundle.
 */
export function waitForWebUiRestartAndReload(): void {
  if (isTauri) return;
  let attempts = 0;
  const maxAttempts = 30;
  window.setTimeout(() => {
    const timer = window.setInterval(async () => {
      attempts += 1;
      try {
        const res = await fetch("/api/auth/status", {
          method: "GET",
          credentials: "same-origin",
          cache: "no-store",
        });
        if (res.ok) {
          window.clearInterval(timer);
          window.location.reload();
          return;
        }
      } catch {
        // Server is still restarting
      }
      if (attempts >= maxAttempts) {
        window.clearInterval(timer);
        window.location.reload();
      }
    }, 1000);
  }, 1500);
}
