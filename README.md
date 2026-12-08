**English** · [Français](README.fr.md)

# TwitchViewer

[![Latest Release](https://img.shields.io/github/v/release/sonny3828/TwitchViewer?style=flat&label=Release&color=9146ff)](https://github.com/sonny3828/TwitchViewer/releases/latest)
[![Windows Build](https://img.shields.io/github/actions/workflow/status/sonny3828/TwitchViewer/release.yml?style=flat&label=GitHub%20Actions)](https://github.com/sonny3828/TwitchViewer/actions/workflows/release.yml)
[![Stack](https://img.shields.io/badge/Rust%20%2B%20Tauri%20v2-Svelte%205-24292e?style=flat)](https://v2.tauri.app/)
[![Platform](https://img.shields.io/badge/Windows%20%7C%20Linux-x86__64-0078d6?style=flat)](https://github.com/sonny3828/TwitchViewer/releases)
[![License All Rights Reserved](https://img.shields.io/badge/License-All_Rights_Reserved-8b1e24?style=flat)](./LICENSE)

Ultra-lightweight Windows desktop application built with **Rust + Tauri v2** to automate Twitch channel tracking, channel points harvesting, Twitch Drops, watch-time accumulation, and chat giveaway detection in the background.

See [CHANGELOG.md](CHANGELOG.md) for the complete version history.

---

## 1. Overview

Unlike tools built on Electron or hidden browsers (Chromium/Puppeteer), **TwitchViewer** operates strictly at the **network protocol layer**:

- **Zero video playback and zero HLS decoding**: no GPU load and no video bandwidth usage.
- **Zero headless browsers**: no hidden Chromium processes consuming hundreds of megabytes of RAM.
- **True WebView destruction in System Tray**: clicking the window close button (`X`) completely destroys the WebView2 instance to free graphics memory, keeping only the native Rust engine running in the **System Tray** (target: **< 25–30 MB RAM** and near **0% CPU**). Clicking the tray icon recreates the UI instantaneously and resynchronizes state.

---

## 2. Preview

> *Screenshot placeholders prepared in `docs/screenshots/` (`channels-view.png` and `giveaway-settings.png`).*

| Main Channels View (live status, offline points & 2-tier badges) | Giveaway Detector & Blacklist Settings |
| :---: | :---: |
| ![Main Channels View](docs/screenshots/channels-view.png) | ![Giveaway Detector Settings](docs/screenshots/giveaway-settings.png) |

---

## 3. Core Features

### 2-Tier Multi-Channel Architecture & Simplified 2-Slot Management
- **Tier 1 — Active Watching (Spade `minute-watched`)**: explicit **Slot 1** and **Slot 2** banner at the top of the Channels tab with direct live-channel dropdown selectors, 1-click **Release (`×`)**, **Auto (Priorities)** vs. **Manual (Locked)** modes (auto-releasing when a stream goes offline), direct **`Slot 1` / `Slot 2`** buttons on every live channel card, and strictly 4 exclusive badges (`SLOT 1`, `SLOT 2`, `CHAT`, `PAUSED`).
- **Tier 2 — Authenticated Multiplexed IRC Chat Presence**: every active (`enabled`) channel outside Slot 1 / Slot 2 automatically runs in **`CHAT`** mode on the authenticated IRC WebSocket (`wss://irc-ws.chat.twitch.tv:443`, online and offline via a 650 ms spaced `JOIN` queue) so third-party bots (**Nightbot**, **StreamElements**, **Wizebot**, **Streamlabs**…) track `!myuptime` / `!watchtime` continuously alongside giveaway and raid monitoring. No chat history is retained in memory.

### Real-Time Monitoring & Offline Points
- Live status indicator (**green** online / **red** offline), game/category, stream title, viewer count, and **zero-overhead live watch timers** (`14m 20s` / `01:14:20`, distinguishing Active Watching vs. IRC Chat Presence, computed purely in the UI from Rust Unix timestamps).
- **Automatic Subscriber (`SUB` / `SUB T1–T3`) detection & `Sub` quick filter**: detects your subscription status and Tier (`×1.2` / `×1.4` / `×2.0`) with zero extra API calls (GraphQL + IRCv3 `USERSTATE`), persists it offline, and shows an understated badge next to the channel name.
- **Channel points balance displayed permanently, including for offline channels**, alongside session gains (`+450 pts`) and an **estimated hourly rate (`~XXX pts/h`)** displayed exclusively on the 2 active watching slots (dynamically factoring in Sub multiplier and bonus chest auto-claim).
- Optional per-channel watch-time goals (notify only, or notify and automatically switch to the next priority channel).

### Automated Harvesting & Watch Streak Preservation
- **Channel points** via `minute-watched` heartbeats, with an optional **Prioritize subscribed (Sub) channels** setting (`T3 → T2 → T1`, then manual priority) to maximize channel point multipliers on the 2 active Spade slots.
- **Bonus chests (+50 pts)** auto-claimed via **Hermes WebSocket** push events plus a lightweight **GraphQL fallback every 2 min 30s** on active watching channels (with inline mutation fallback if persisted query hashes rotate).
- **Watch Streak Priority** *(enabled by default)*: when all active Spade slots are occupied and another enabled channel goes live, the scheduler temporarily lends **1 non-Drops slot for 7 minutes** (once per live broadcast session) to validate its Twitch Watch Streak (+300 to +450 pts), then automatically restores the slot to the previous priority channel without ever interrupting an active Twitch Drop.
- **Twitch Drops Catalog, 1-Click Auto-Farm (`Auto-Switch`) & Dual-Slot Conflict Resolution**: lists **all currently active Twitch Drop campaigns** in compact collapsed-by-default accordion cards with instant search (game, campaign, or reward), quick filters (*All*, *In Progress*, *Linked Account*, *Completed*), verified account-link checks (`isAccountConnected`), automatic **Auto-Claim** at 100% with Hermes v1 live progress, **1-click `Farm` / `Stop` Auto-Farm** (automatically picks a live eligible channel from `allow.channels` or `DropsEnabled` category streams on a temporary non-destructive slot and auto-switches to another live channel if the streamer goes offline, stopping automatically at 100% claimed), and an interactive **Drops Conflict Banner** when both active slots have Drops simultaneously.
- Individual opt-in toggles for **Raids** auto-join and **Moments** auto-claim.

### IRC Giveaway Detector v2 & Anonymous Giveaway Radar (`justinfan`)
- **Sliding-window detection (Level 1 — `!` commands)** based strictly on **unique users** (default: `8` unique users within `45s`), editable blacklist, and configurable per-channel/command cooldown (`15 min` default).
- **Level 2 — Plain words without `!` (anti-false-positive safeguards)**: opt-in detection of isolated giveaway words (`sot`, `obsidian`, `code`…) protected by IRCv3 `emotes=` filtering, strict single alphanumeric token (`2–24` chars), stricter threshold (`12` users / `35s`), editable EN/FR stopwords list, **3-minute Mod/Streamer/Bot announcement boost**, and editable **Priority Keywords** whitelist.
- **Dedicated Giveaway Radar tab (anonymous read-only `justinfan` IRC pool)**: completely isolated from your Twitch account (never sends `PRIVMSG`), shards ~85 live channels per socket with 16 `JOIN`s / 10s throttling and a configurable global cap (150–300 live channels). Supports both **bulk `.txt` channel imports with auto-tags** (300+ channels) and **automatic Twitch Category scanning** (e.g. *Sea of Thieves*, filtered by language, viewer count, and title keywords), with a persistent 100-alert feed and 1-click **Ignore this word**.
- **Native clickable Windows Toast notifications** on every detection (even while WebView is destroyed in the System Tray): displays the channel, detected command/word, source, and unique user count. Clicking opens `https://twitch.tv/<channel>` directly in your default browser.
- **Multi-Channel Discord Webhooks, Visual Embed Editor & `@username` Chat Mentions**: route 12 event types (Giveaways detected / participated / won, Drops, Bonus Chests, Watch Streaks, Raids, Moments, Live/Offline status, whole-word `@username` chat mentions, System alerts) to one or more Discord channels with **default English** templates (configurable per webhook: `English`, `Français`, or `Same as app`), a built-in **Visual Message & Embed Editor** with clickable dynamic `{variables}` and a **Live Discord Preview**, configurable role/user pings (`@here`, `@everyone`, `<@&ROLE_ID>`, `<@USER_ID>`), source & tag/category filters (e.g. `#giveaways-sot`), automatic HTTP `429` rate-limit handling, and 1-click template testing.
- **Chat auto-send (`PRIVMSG`)**: **disabled by default** on main channels (and impossible on the anonymous Radar), with a separate opt-in toggle for plain words, randomized human delay (*jitter*, `2–7s`), IRC scope verification (`chat:read` / `chat:edit`), and clear logging of IRC server `NOTICE` responses.

### Optional Mobile Push Notifications (`ntfy`) & Remote Web Interface (`--web-ui`)
- **Mobile Push Notifications via `ntfy` (disabled by default)**: optional collapsible **Mobile Push Notifications (ntfy)** section in Settings supporting **[ntfy.sh](https://ntfy.sh)** (or self-hosted `ntfy` with optional Bearer token) to push real-time phone alerts for Giveaway detections, Giveaway auto-participations, Giveaway win mentions, and claimed Twitch Drops — with clickable links straight to `https://www.twitch.tv/<channel>` and a 1-click **Test notification** button.
- **Built-in Opt-In Full Web Interface (`--web-ui`, disabled by default)**: embeds the **100% full Desktop Svelte 5 interface** directly inside the single Rust binary (`rust-embed`, zero external files, **zero open ports when disabled**), backed by an authenticated universal IPC bridge (`POST /api/invoke`) and real-time Server-Sent Events (`GET /api/events`). Works alongside the Windows desktop UI or in pure **`--headless`** mode on a PC or Linux (`Ubuntu 24.04`) VPS, protected by an auto-generated 16-character password (customizable via CLI, env var, or Settings) and `HttpOnly` session cookies. Manage 100% of TwitchViewer from any desktop or smartphone browser (LAN, Tailscale, WireGuard): Channels & Slots, Drops Catalog & Auto-Farm, Giveaways & anonymous Radar, disk-persisted Stats & Live Logs, remote Twitch Auth (Device Code Flow + token), Multi-Channel Discord Webhooks & Visual Embed Editor, `ntfy` push notifications, and JSON Import/Export.

### Windows Integration, In-App Updater & Built-in Bilingual UI (EN / FR)
- **Built-in In-App Updater & Post-Update Patch Notes (Windows & Linux)**: checks GitHub Releases automatically on startup and every 6 hours, supports Windows **Installed** (silent NSIS) & **Portable** (`.exe.old` swap) as well as **Linux `x86_64` (`--headless --web-ui` & GUI)** with mandatory **SHA-256** verification (`SHA256SUMS.txt` / `SHA256SUMS-linux.txt`), `chmod 0755`, atomic swap with rollback, same-PID `exec()` restart preserving CLI flags on headless Linux, automatic browser reload, forced updating when **3+ versions behind**, and localized **What's New** patch notes after updating.
- **Native English & French interface**: automatic Windows locale detection (`Auto (System)`, `English`, `Français`) with an instant language switcher in Settings (no restart required), translating 100% of the UI, System Tray menu, native Windows Toast notifications, and activity logs.
- Launch on Windows startup (`autostart`), start minimized directly in the System Tray (0 WebView2 processes at boot).
- Dynamic System Tray context menu: *Open TwitchViewer*, *X active watching / Y monitored chats*, *Pause / Resume*, *Quit completely*.
- Optional hot-toggleable **Debug Mode** in Settings (disabled by default) to keep the live Activity Log clean during everyday use and reveal detailed technical diagnostics (Spade, HLS, Hermes, Auth, IRC) with a `DEBUG` badge whenever troubleshooting.
- Full JSON configuration Import / Export (OAuth credentials are never exported).

---

## 4. Installation

### Method 1 — Direct Download (Recommended)

1. Open the **[Releases](https://github.com/sonny3828/TwitchViewer/releases/latest)** page (see [CHANGELOG.md](CHANGELOG.md) for detailed release notes).
2. Download either:
   - **Windows**: `TwitchViewer-<version>-x64-portable.exe` (or `.zip`), `TwitchViewer_<version>_x64-setup.exe`, or `.msi`.
   - **Linux (`x86_64` / Ubuntu 24.04)**: `TwitchViewer-<version>-linux-x86_64` or `TwitchViewer-<version>-linux-x86_64.tar.gz`.
3. All published binaries are **built automatically by GitHub Actions** (`windows-latest` & `ubuntu-latest`) directly from this public repository.

#### Security, Windows SmartScreen & Integrity Verification

- **Windows SmartScreen warning**: on first launch, Windows may display *"Windows protected your PC"*. Because this software is distributed free of charge by an independent developer without a paid commercial code-signing certificate, Windows shows this generic warning; it is not a virus detection. Click **More info** → **Run anyway**.
- **SHA-256 verification**: every release includes `SHA256SUMS.txt` and a SHA-256 hash table generated directly by GitHub Actions. Verify any downloaded file in PowerShell:
  ```powershell
  Get-FileHash .\TwitchViewer-1.0.0-x64-portable.exe -Algorithm SHA256
  ```
  Compare the output with `SHA256SUMS.txt` or the release notes table.
- **Transparency**: each release includes a **VirusTotal** scan link, and you can inspect the full source code and compile the application yourself at any time.

---

### Method 2 — Build from Source

#### Prerequisites (Windows 10 / 11)
- **Rust** (`rustup`, `stable-x86_64-pc-windows-msvc` toolchain)
- **Visual Studio C++ Build Tools** (*Desktop development with C++* workload)
- **Node.js** (v20+ / LTS)
- **Microsoft Edge WebView2 Runtime** (preinstalled on Windows 10/11)

#### Commands

```powershell
git clone https://github.com/sonny3828/TwitchViewer.git
cd TwitchViewer

# Install frontend dependencies
npm ci

# Run in development mode
npm run tauri dev

# Build optimized standalone executable (src-tauri/target/release/twitch-viewer.exe)
npm run tauri build -- --no-bundle

# Build standalone executable + Windows installers (NSIS & MSI)
npm run tauri build
```

---

## 5. Quick Start Guide

### 1. Connect your Twitch Account
Click **Connexion Twitch** in the top bar. Credentials are stored encrypted in **Windows Credential Manager** (no password is ever entered or stored):

- **Device Code Flow (Recommended)**: generate an activation code, open `https://www.twitch.tv/activate`, and confirm the code on Twitch. An optional advanced field also supports providing a custom `Client-ID`.
- **Alternative Method — Browser `auth-token` Cookie (Guaranteed fallback)**:
  1. Open `https://www.twitch.tv` signed into your account and press **F12** (Developer Tools).
  2. Go to **Application** (Chrome/Edge) or **Storage** (Firefox) → **Cookies** → `https://www.twitch.tv`.
  3. Copy the value of the **`auth-token`** cookie and paste it into the *Cookie auth-token / Token* tab in TwitchViewer.

### 2. Add & Prioritize Channels
- In the **Channels** tab, enter a Twitch username and click **+ Ajouter**.
- Drag and drop rows or use the `▲` / `▼` arrows to adjust priority (`#1` has top priority for active watching slots).
- Understanding live badges:
  - **Visionnage actif (Points/Drops)**: channel occupies one of the 2 active Spade slots.
  - **Présent chat (Watchtime/Giveaway)**: multiplexed IRC client is joined in the channel's chat (third-party bot watchtime + giveaway monitoring if enabled).
  - **Watch Streak (X/7 min)**: channel is temporarily borrowing a non-Drops slot for 7 minutes to validate its Watch Streak.

### 3. Configure the Giveaway Detector
- In **Settings → Giveaway Detection (IRC Chat) & Windows Notifications**:
  - Adjust unique-user threshold (`8` default), sliding window (`45s`), cooldown (`15 min`), human jitter range (`2000–7000 ms`), and editable command blacklist.
  - Toggle Windows clickable notifications and optional auto-send (globally or per channel via `GW: ON/OFF` and `Auto: ON/OFF/Global`).
  - Use the built-in **Simulate Detection + Notification** box to test the sliding window, blacklist, logs, and clickable Windows Toast without sending any real chat message.

### 4. Remote Control from Your Phone (`ntfy` & `--web-ui`, Optional)
Both features are **off by default** and open zero ports unless explicitly enabled:

- **Mobile Push Alerts via `ntfy.sh`**:
  1. Install the free **ntfy** app on Android or iOS and subscribe to a unique private topic name (e.g. `twitchviewer-my-secret-topic`).
  2. In TwitchViewer **Settings → Mobile Push Notifications (ntfy)**, enable **ntfy**, enter your topic (default server `https://ntfy.sh`, optional token if self-hosted), pick your events (Giveaway detected / participated / won, Drop claimed), save, and click **Test notification**.
- **Built-in Web Interface (`--web-ui`) — Desktop or Linux Headless**:
  - Enable **Settings → Remote Web Interface (`--web-ui`)** to start the local server (`127.0.0.1:8787` by default, or `0.0.0.0` over a private VPN like Tailscale/WireGuard) and copy the auto-generated 16-character password.
  - Or launch directly from CLI (Windows or Ubuntu 24.04 Linux):
    ```bash
    # Show all CLI flags (works over SSH without DISPLAY / GTK)
    ./twitch-viewer --help

    # Desktop / background with Web UI on port 8787
    ./twitch-viewer --web-ui --web-host 127.0.0.1 --web-port 8787

    # Pure headless Linux server over SSH (zero GTK / zero X11 / no xvfb needed, clean SIGINT/SIGTERM stop)
    ./twitch-viewer --headless --web-ui --web-host 0.0.0.0 --web-port 8787

    # Set your own custom Web UI password directly via CLI or environment variable
    ./twitch-viewer --set-web-password "MyCustomPassword"
    TWITCHVIEWER_WEB_PASSWORD="MyCustomPassword" ./twitch-viewer --headless --web-ui --web-host 0.0.0.0 --web-port 8787
    ```
    > On first `--headless` launch, the auto-generated 16-character Web UI password is printed once in the terminal and saved in `~/.local/share/com.twitchviewer.app/config.json`. You can change it at any time via `--set-web-password`, `TWITCHVIEWER_WEB_PASSWORD`, or **Settings → Remote Web Interface (`--web-ui`)** directly inside the browser or desktop app (100% identical UI, with Windows-only options automatically hidden on Linux). If your shared VPS IP hits `HTTP 429` on the free public Drops catalog fallback, you can add a free `dropsalerts.com` API key in **Settings → 2-Tier Architecture**. Twitch credentials are stored locally with `0600` permissions in `~/.local/share/com.twitchviewer.app/session.json`. (`--web-bind` is accepted as an alias for `--web-host`.)

---

## 6. Roadmap

> *This roadmap is indicative and subject to change based on Twitch protocol updates and priorities.*

- [x] 2-tier multi-channel architecture (2 Spade active slots + unlimited multiplexed IRC chat presence)
- [x] Real-time channel monitoring with permanent offline channel points balance
- [x] Automated bonus chest (+50 pts) harvesting with Hermes + 2 min 30s GraphQL fallback
- [x] Twitch Drops tracking and 100% Auto-Claim
- [x] Watch Streak Priority (7-minute temporary non-Drops slot loan per live session)
- [x] Sliding-window IRC giveaway detector, editable blacklist, clickable Windows Toast notifications & opt-in jittered auto-send
- [x] Low-RAM System Tray lifecycle (WebView2 destruction on close) & Windows autostart
- [x] Built-in English / French (EN / FR) localization across UI, System Tray, notifications & logs
- [ ] Channel profiles / switchable channel lists
- [ ] Advanced per-channel statistics and historical charts
- [ ] UI themes and appearance customization
- [ ] Auto-pause or automatic 1-slot cap when a Twitch stream is actively open in the browser

---

## 7. Technical Architecture

| Layer | Technology / Protocol | Role |
| :--- | :--- | :--- |
| **Backend & Shell** | Rust + Tauri v2 (`tokio`, `reqwest`, `tokio-tungstenite`) | Low-footprint async engine (2 Tokio worker threads), System Tray, WebView2 lifecycle |
| **Frontend** | Svelte 5 + TypeScript + native CSS | Minimalist dark UI with zero Virtual DOM (~35 KB gzip), destroyed on close to tray |
| **Data API** | Twitch GraphQL (`gql.twitch.tv/gql`, batched HTTP/2) | Live statuses, online & offline channel points, Drops inventory, claim mutations |
| **Watching** | Twitch Spade (`minute-watched`, Base64) | Watch-time accounting on active Tier 1 slots |
| **Real-Time** | Twitch Hermes WebSocket (`wss://hermes.twitch.tv/v1`) | Stream up/down, bonus chests, points earned, Drop progress, Raids, Moments |
| **Chat & Giveaways** | Twitch IRC WebSocket (`wss://irc-ws.chat.twitch.tv:443`) | Single multiplexed connection across all live channels (Tier 2), zero chat history in RAM |
| **OS & Storage** | WinRT Toast XML (`windows` crate) + `keyring` | Clickable native Windows Toasts (`activationType="protocol"`), DPAPI credentials in Windows Credential Manager, atomic JSON storage (`%APPDATA%\com.twitchviewer.app\`) |

---

## 8. Disclaimer

This project is an independent tool, not affiliated with Twitch Interactive, Inc. Automating Twitch interactions — especially the optional **chat auto-send** feature (disabled by default) — should be used responsibly and at your own discretion with respect to the [Twitch Terms of Service](https://www.twitch.tv/p/legal/terms-of-service/) and individual channel rules.

---

## License

**All Rights Reserved** — Copyright (c) 2026 `sonny3828`.

This source code is made publicly available strictly for **transparency and personal use**. Any copying, modification, redistribution, sublicensing, commercial use, or resale of all or part of this software and its source code is strictly prohibited without the prior written permission of the author. See [LICENSE](./LICENSE) for the full text.
