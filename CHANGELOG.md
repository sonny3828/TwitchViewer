**English** · [Français](CHANGELOG.fr.md)

# Changelog

All notable changes to **TwitchViewer** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [Unreleased]

## [1.12.1] - 2026-12-08

### Fixed
- **Drops Catalog `HTTP 429` Cooldown, Disk Cache & Optional `dropsalerts.com` API Key on VPS**:
  - Added strict `Retry-After` / 5-minute backoff cooldown (`public_catalog_backoff_until`) on `fetch_public_drops_catalog` so `HTTP 429` responses never loop back-to-back requests, and surfaced clear bilingual EN/FR rate-limit logs instead of masking them behind `ViewerDropsDashboard`.
  - Persisted the public Drops catalog fallback in `state_cache.json` (hydrated on boot with up to 12 hours of stale grace during `HTTP 429` windows) so restarts and self-updates on VPS reuse the catalog seamlessly.
  - Added an optional **Drops catalog API key (`dropsalerts.com`)** field (`X-API-Key`) under **Settings → 2-Tier Architecture** to lift shared VPS IP limits (1 req/5 min → 1 req/min per key), and stopped sending Web `Origin`/`Referer` headers on the Android GraphQL profile (`gql.rs`).
- **Clean Linux / Headless UI Without Windows-Only Options or Labels**:
  - Exposed backend host `platform` (`windows` / `linux` / `macos`) and `is_headless` in `AppSnapshot` so browsers connecting to a Linux VPS accurately reflect the server OS.
  - Automatically hid Windows-only checkboxes on Linux and `--headless` (*Launch on Windows startup*, *Start minimized in System Tray*, *Closing (X) to System Tray*, *Clickable Windows notifications* in Settings & Giveaways Radar) and updated Auth / JSON / Discord / Simulator labels to remove Windows Credential Manager / System Tray references on Linux (EN/FR).

## [1.12.0] - 2026-12-08

### Added
- **Full Linux In-App Self-Updater (Headless `--web-ui` & Linux GUI)**:
  - Migrated the In-App Updater (`src-tauri/src/updater.rs`, `src-tauri/src/commands/updater.rs`) to `RuntimeContext` so automatic background checks (5s after boot + every 6 hours), manual checks, and 1-click updates work identically in `--headless --web-ui` and Desktop modes.
  - Added Linux `x86_64` asset & checksum selection (`TwitchViewer-<version>-linux-x86_64` + mandatory `SHA256SUMS-linux.txt` cryptographic verification), atomic same-filesystem staging with `chmod 0755` and automatic rollback on failure, `.old` cleanup on next boot, and post-update **What's New** Patch Notes in headless mode.
  - Preserved all original CLI arguments across restarts: in Linux `--headless`, the server flushes the HTTP response, cleanly stops `--web-ui` to free the port, and replaces the process image in-place via `exec()` (keeping the exact same PID for `systemd` / `tmux` / SSH); remote browsers automatically reload once the updated server is back online.
- **Full Desktop UI Embedded in `--web-ui` (100% Desktop/Web Parity via `rust-embed`, `/api/invoke` & SSE `/api/events`)**:
  - Replaced the standalone mini HTML page (`web_ui.html`) by embedding the full compiled Svelte 5 frontend (`dist/`) directly inside the single Rust binary via `rust-embed` (with SPA fallback, static asset MIME/caching, and path-traversal guards).
  - Added a universal frontend IPC & browser bridge (`src/lib/bridge.ts`) automatically detecting `window.__TAURI_INTERNALS__`: native Tauri Desktop calls remain untouched while external PC/smartphone browsers transparently route every `invoke(cmd, args)` to authenticated `POST /api/invoke`, subscribe to live `tv://*` backend events over SSE `GET /api/events` (with auto-reconnect and state re-hydration), open external links in new tabs, copy text even over plain HTTP, and handle JSON config / Radar file import & export via browser file pickers and Blob downloads.
  - Refactored all ~60 Rust commands (`auth`, `channels`, `discord`, `radar`, `system`, `updater`) into shared `RuntimeContext`-backed `*_core` functions dispatched identically from Tauri Desktop and `--headless --web-ui`, giving headless VPS servers 100% access to Channels & Slots, Twitch Drops catalog + Auto-Farm, Giveaways & anonymous Radar, disk-persisted Stats & Live Logs, remote Twitch Auth (Device Code Flow + manual `auth-token`), Multi-Channel Discord Webhooks & Visual Embed Editor, `ntfy` mobile push notifications, and all Settings.
  - Added a bilingual EN/FR Web UI login screen + top-bar **Lock Web UI** button (browser mode only) and `@media (max-width: 720px)` smartphone responsiveness (smooth full-page scroll and horizontal tab strip).
- **Headless Web UI Password Management (CLI, Env Var, First-Boot Display & In-Web-UI Change)**:
  - Displayed the freshly auto-generated 16-character Web UI password once in the terminal on first `--headless` launch (alongside the `config.json` path).
  - Added `--web-password <PASS>` (and `TWITCHVIEWER_WEB_PASSWORD` environment variable) to set a custom Web UI password at startup, plus `--set-web-password <PASS>` to update `config.json` directly from CLI without starting the server.
  - Added a protected `POST /api/auth/password` endpoint (constant-time verification, hot password update without restarting the server, revoking other sessions) alongside direct password editing in **Settings → Remote Web Interface (`--web-ui`)**.

### Fixed
- **True GTK-Free Linux `--headless` / `--help` / `--version` CLI Mode & Embedded Linux GUI Assets (`custom-protocol`)**:
  - Parsed all CLI flags (`-h`/`--help`, `-V`/`--version`, `--headless`, `--web-ui`, `--web-host` / `--web-bind`, `--web-port`, `--autostart`) at the very top of `run()` before initializing `tauri::Builder`, `tao`, GTK, or System Tray so running over SSH without `DISPLAY` never panics in `gtk::rt::init`.
  - Introduced `RuntimeContext` (`Desktop(AppHandle)` vs `Headless(Arc<AppState>)`) to decouple the background Twitch engine, Giveaways Radar, Discord webhooks, `ntfy` push notifications, and embedded `--web-ui` HTTP server from Tauri; `--headless` now runs strictly on a pure 2-thread Tokio runtime with clean `SIGINT` / `SIGTERM` shutdown and zero X11/Wayland/GTK requirement.
  - Added `[features] custom-protocol = ["tauri/custom-protocol"]` in `src-tauri/Cargo.toml` and switched the Linux GitHub Actions job from plain `cargo build --release` to `npm run tauri build -- --no-bundle` so the Linux `x86_64` binary embeds `dist/` via `tauri://localhost` (fixing the blank WebKitGTK `Could not connect to localhost: Connection refused` screen in XFCE/xRDP) and added a headless CI smoke test without `DISPLAY`.

## [1.11.1] - 2026-12-08

### Fixed
- **Cross-Platform Radar Tag Filename Inference on Linux CI**:
  - Updated `radar::parser::infer_tag_from_filename` to split on both `/` and `\` separators so Windows-style file paths are parsed identically on Linux and macOS (fixing the `infers_tag_from_txt_filename` unit test failure on `ubuntu-latest`).

## [1.11.0] - 2026-12-08

### Added
- **Opt-In Mobile Push Notifications (`ntfy`) & New Giveaway Events in Multi-Channel Discord Webhooks**:
  - Added a discreet, collapsible **Mobile Push Notifications (ntfy)** section in **Settings** (`ntfy_enabled: false` by default, hiding all inputs while disabled) with per-event toggles (`Giveaway detected`, `Giveaway participated`, `Giveaway won`, `Twitch Drop claimed`) and a **Test notification** button with inline feedback.
  - Added a non-blocking async Rust `ntfy` push dispatcher (`src-tauri/src/push_notify.rs`) sending `POST <server>/<topic>` with RFC 2047 UTF-8 `Title`, `Priority`, `Tags`, clickable `Click: https://www.twitch.tv/<channel>`, and optional `Authorization: Bearer <token>`, plus EN/FR chat giveaway-win mention detection (`detect_giveaway_win_message`).
  - Integrated **`Giveaway participated (auto-sent)`** (`giveaway_joined`) and **`Giveaway won (chat win mention)`** (`giveaway_won`) directly into the existing **Multi-Channel Discord Webhooks** system (with EN/FR default templates, visual embed editor, and live preview — avoiding any duplicate Discord settings).
- **Opt-In Built-In Responsive Web Interface (`--web-ui` / `--web-port` / `--web-bind` / `--headless`)**:
  - Added a zero-dependency Tokio HTTP/1.1 embedded mobile-first Web Dashboard (`src-tauri/src/web_ui/`) that is **strictly disabled by default** (`web_ui_enabled: false`, zero network port opened when off) and can be toggled in **Settings** or launched via CLI flags (`--web-ui`, `--web-port <port>`, `--web-bind <ip>`, `--headless`).
  - Secured remote access with an auto-generated random 16-character password (viewable, copyable, and regeneratable in Settings), constant-time verification, and 24-hour HttpOnly session cookies, exposing Overview, Drops (search, filter, 1-click Farm/Stop), Channels & Giveaways (Slot 1 & Slot 2 live assignment, release, Auto/Manual mode toggle, add/remove, Drops focus + recent giveaways), and Live Activity Log (respecting `debug_mode`) in native EN/FR.
- **Linux `x86_64` Build in GitHub Actions & Cross-Platform Readiness**:
  - Added a parallel `build-linux` (`ubuntu-latest`) job and `attach-linux-release` step to `.github/workflows/release.yml` that installs WebKitGTK/AppIndicator/patchelf dependencies, runs `npm run check`, `npm run build`, `cargo check`, and `cargo test`, compiles the Linux `x86_64` binary (`TwitchViewer-<version>-linux-x86_64`, `.tar.gz`, `SHA256SUMS-linux.txt`), uploads it to workflow artifacts, and attaches it to GitHub Releases.
  - Scoped `keyring` (`windows-native`) to Windows targets, added `0600`-permissioned XDG session storage for Linux (`src-tauri/src/storage/secrets.rs`), and added `/proc/self/statm` process memory reporting on Linux (`src-tauri/src/system/metrics.rs`).

## [1.10.1] - 2026-12-08

### Fixed
- **Drops Auto-Farm Global Twitch Channel Discovery (`systemFilters: [DROPS_ENABLED]`) & Temporary Slot 1 Visibility**:
  - Fixed a GraphQL variable type mismatch (`$tags: [ID!]` instead of `[String!]`) in `fetch_live_channels_for_drops_campaign` that caused open-category Drops Auto-Farm lookups across Twitch to return 0 live channels and remain stuck on *Waiting for live*.
  - Switched global Twitch category discovery to Twitch's live `systemFilters: [DROPS_ENABLED]` filter (querying both `game(name)` and `game(id)` with automatic unfiltered and authenticated fallbacks, plus global `streams` fallback for game-less Twitch badge events) and added single-retry handling for transient `{"data":{}}` public GQL glitches.
  - Displayed temporary Auto-Farm channels directly inside **Slot 1** of the **Channels** tab (with an `Auto-Farm` badge, live status, `DROPS ACTIVE` pill, and one-click **Stop** button) without permanently cluttering the user's saved favorite channels list.

## [1.10.0] - 2026-12-08

### Added
- **Campaign Type Classification (`watch` vs `sub_gift` / `other`), Non-Farmable Badges & `Farmable` Filter in Twitch Drops**:
  - Audited Twitch GraphQL & public catalog fields (`__typename`, `timeBasedDrops`, `requiredMinutesWatched`, `requiredSubs`, `eventBasedDrops`, `detailsURL`) in the Rust backend to classify every active campaign as **`watch`** (`is_farmable = true`, requires at least one watch-time tier with `requiredMinutesWatched > 0` and `requiredSubs == 0`), **`sub_gift`** (`is_farmable = false` with optional `required_subs` count for paid subscriptions / gift-sub *Support a Streamer* rewards), or **`other`** (`is_farmable = false` for 0-minute / event-only / external conditions).
  - Enforced backend protection rejecting Auto-Farm startup on any campaign with `is_farmable == false` and excluded non-farmable campaigns from Tier-1 watch-slot Drops prioritization.
  - Updated the **Twitch Drops** tab UI to remove the **Farm / Stop** button on non-farmable campaigns, display clean status badges (*Gift X sub(s)* / *Sub required* / *Non-farmable*), show the exact unlock condition plus a discreet **View on Twitch ↗** (`detailsURL` / `accountLinkURL`) link when expanded, and added a **`Farmable (N)`** quick filter (selected by default alongside *All*, *In Progress*, *Linked Account*, and *Completed*) with full EN/FR i18n.
- **Full Active Twitch Drops Catalog, Collapsed-by-Default Campaign Cards, Search & 1-Click Auto-Farm (`Farm` / `Stop` + Auto-Switch)**:
  - Fetches **all** `ACTIVE` Twitch Drop campaigns via `ViewerDropsDashboard` enriched in batches (`DropCampaignDetails`, 20 campaigns per request with a 10-minute cache) and merged with real-time `Inventory` progress/claims, exposing the complete catalog to the Drops tab instead of only monitored games.
  - **Clean, compact Drops UI**: all campaign cards start **collapsed by default** (`expanded = false`) with game artwork, campaign/game title, claimed counter (`X / Y claimed`) and inline progress bar when started, status badges (*Farming*, *Waiting for live*, clickable *Account link required*, *Completed*), manual chevron expand/collapse for individual reward tiers (`10 min` → `30 min` → `60 min`), instant search (game, campaign, or reward name), and quick filters (*Farmable*, *All*, *In Progress*, *Linked Account*, *Completed*).
  - **1-Click Campaign Auto-Farm & Automatic Live Rotation (`Auto-Switch`)**: clicking **Farm** on any active watch-time campaign automatically locates an eligible live channel (checking `allow.channels` for restricted campaigns or `DropsEnabled` live category streams via `DirectoryPage_Game`), activates HLS + Spade + IRC on a temporary non-destructive Drops slot (never cluttering saved favorite channels), automatically switches to another eligible live channel if the streamer goes offline (via Hermes `StreamDown`, HLS 404, or 60s health check, logging `[Drops Auto-Farm]` transitions), retries every 60s if no eligible stream is online, and stops/cleans up automatically as soon as 100% of rewards are claimed or when clicking **Stop**.
- **Collapsible Campaign Accordion Cards in the Twitch Drops Tab**:
  - Grouped all Drop reward tiers belonging to the same campaign (`campaign_id`) into clean collapsible campaign cards with rewards sorted ascending by required watch time (e.g. `10 min` → `30 min` → `60 min`), alongside campaign-level search and status filters.
  - Expanded campaign view displaying optional campaign description, eligible category/channels info, account-linking callout when needed, and a structured grid of all reward items with thumbnail, required time, dedicated progress bar (`X / Y min` + `%`), individual status (*Pending*, *In Progress*, *Ready to claim* with manual **Claim** button, *Claimed*), and campaign-level tab count.

### Fixed
- **Detection of Externally Claimed Twitch Drops via `Inventory.gameEventDrops`**:
  - Parsed both `dropCampaignsInProgress` and the global `gameEventDrops` history (`id`, `name`, `totalCount`, `lastAwardedAt`) from Twitch's `Inventory` GraphQL query, and collected all `benefit.id` values from each reward's `benefitEdges` (plus `DropCampaignDetails` `self { isClaimed }` fields).
  - Cross-matched all active campaign tiers against `gameEventDrops` (using `lastAwardedAt >= startAt - 24h`, or `totalCount > 0` when dates are omitted) so rewards already claimed in a browser or mobile app are accurately marked `is_claimed = true` with `current_minutes = required_minutes` (eliminating misleading `0/60 min` displays).
  - Marked 100%-claimed campaigns as `is_completed = true`, blocked Auto-Farm startup on completed campaigns in the Rust backend (and auto-stopped if already active), excluded completed campaigns from Tier-1 Drops prioritization and from the default **Farmable** filter, and routed them straight to **Completed** with the `Completed` badge and no **Farm** button.
- **Full Active Twitch Drops Catalog Resilience (`ViewerDropsDashboard`, `DropCampaignDetails` & Public Catalog Fallback)**:
  - Fixed an early-exit bug in `fetch_active_drop_campaigns` that returned an empty `[]` before trying Twitch's active persisted `ViewerDropsDashboard` query (`c16bb890...`, both `fetchRewardCampaigns: false` and `true`) across all profiles (`Android` -> `Session` -> `Web`), alongside lightweight and rich inline GraphQL fallbacks.
  - Added full Twitch mobile/web GQL headers (`Accept`, `Accept-Language`, `Origin`, `Referer`, `Client-Session-Id`) with automatic single retry on edge `{"data":{}}` empty-data glitches, updated `HASH_CLAIM_DROP_REWARDS` to Twitch's active hash, and upgraded `DropCampaignDetails` batching (20 campaigns/request) to try persisted queries (`user_id` & `login`) before inline fallback.
  - Made `parse_drop_campaigns` parse each campaign entry individually (and ignore `null` nested array entries) so a single malformed campaign can never discard the entire dashboard list, added localized EN/FR diagnostic logs (`[Drops Dashboard]` / `[Drops Catalog]`) in Debug Mode, and ensured instant UI snapshot refresh after manual Drops sync.
  - Added an automatic cookie-less, token-free public Twitch Drops catalog fallback (`https://twitch-drops-api.sunkwi.com/v2/drops`, cached 6–10 min with freshness validation and 60-min stale grace on rate limits) whenever Twitch restricts `ViewerDropsDashboard` on the active OAuth Client-ID (`IntegrityCheckFailed` / `dropCampaigns: null` on Smart TV Device Code Flow), while keeping authentication, Inventory progress, watch heartbeats, and Drop claiming 100% direct to Twitch.

## [1.9.1] - 2026-12-07

### Changed
- **Windows PE Metadata, Release Profile & Antivirus Compatibility**:
  - Embedded complete and consistent Windows PE `VS_VERSION_INFO` metadata (`FileDescription`, `ProductName`, `OriginalFilename`, `InternalName`, `CompanyName`, `LegalCopyright`, plus verified `icon.ico` embedding) via `src-tauri/build.rs`, `src-tauri/Cargo.toml`, and `src-tauri/tauri.conf.json`.
  - Tuned `[profile.release]` (`opt-level = "s"`, `lto = "thin"`, `codegen-units = 1`, `strip = "debuginfo"`) instead of aggressive size-packing + full symbol stripping (`opt-level = "z"`, `lto = true`, `strip = true`) to reduce static ML antivirus false positives.
  - Switched the NSIS installer to `"compression": "zlib"` (replacing LZMA to avoid `obfuscated` heuristics) with `"installMode": "currentUser"` (no unnecessary UAC prompt), kept both `"nsis"` and `"msi"` targets enabled, and added a portable `.zip` archive (`TwitchViewer-<version>-x64-portable.zip` containing `TwitchViewer.exe`) to the GitHub Actions release workflow alongside the standalone `.exe`, `.msi`, and NSIS setup installer.

## [1.9.0] - 2026-12-07

### Added
- **Optional Debug Mode (`debug_mode`) for Live Activity Logs**:
  - Added a persistent `debug_mode` setting in `SystemConfig` (disabled by default, hot-toggleable in **Settings** without restarting) backed by an atomic flag in `AppState` and an `is_debug` marker on `LogEntry`.
  - When **Debug Mode** is disabled (default), the real-time Activity Log stays clean and displays only user-relevant events (points earned, claimed/unlocked Drops, actionable Drops warnings, giveaways & `@mentions`, live online/offline statuses, IRC connection/joins, and real errors).
  - When **Debug Mode** is enabled, all detailed technical diagnostic logs (Spade JSON payloads & 60s `HTTP 204` heartbeats, Usher HLS validation, Hermes WebSocket/Drop progress ticks, `DropCurrentSessionContext` & Drops sync diagnostics, Auth `oauth2/validate` & TV/Console override details, IRC `PONG` keepalive & Twitch `chatters` confirmations) are emitted immediately on the next cycle and highlighted with a subtle `DEBUG` badge in the Activity Log.

### Fixed
- **Authenticated IRC Persistence, `PING`/`PONG` Watchdog, Timer Preservation & Official Twitch `chatters` Self-Verification**:
  - Hardened the authenticated IRC WebSocket (`src-tauri/src/twitch/irc.rs`) with official Twitch Web upgrade headers (`Origin: https://www.twitch.tv`, `User-Agent`), complete `CAP REQ` + `PASS` + `NICK` + `USER` handshake, `ROOMSTATE` join confirmation (alongside `366` and `USERSTATE`), proper outer-loop reconnect on `PART` write failures (fixing a dead-socket hang bug), active **60-second `PING` / 20-second `PONG` timeout** watchdog (reducing half-open TCP recovery from 5 minutes to ~20s), and explicit logging on unexpected server-side `PART` or first keepalive `PONG` verification.
  - Fixed a runtime bug in `engine/mod.rs` (`run_batched_gql_sync` & `StreamUp`) where changing or starting a broadcast wiped `irc_since` to `None` even though the channel remained joined in IRC.
  - Added a 3-minute official Twitch `channel.chatters` presence self-check (via public Android GraphQL) that confirms presence in Logs (`[IRC] Presence confirmed in Twitch official chatters list`) and automatically triggers a clean `PART` + `JOIN` self-heal if a complete chatter list ever reports the account missing.
- **Root-Cause Twitch Drops Progress Fix (Full-Playlist Video HLS Chunk `HEAD`, Single-Stream HLS Focus, Authenticated `PlaybackAccessToken` Verification & `DropCurrentSessionContext`)**:
  - **Video-only Usher HLS & all-chunk `HEAD` sweep (aligned with TwitchDropsMiner Oct 2026)**: removed `allow_audio_only=true` from Usher requests, strictly excluded `audio_only` variants in favor of the lowest **video** variant (e.g. `160p30`), added `Connection: close` on media `.m3u8` fetches, detected HTTP 200 JSON error payloads, and replaced the single-segment `HEAD` with a full zero-bandwidth `HEAD` sweep over **all live playlist chunks** every **20 seconds**.
  - **Strict single-stream Drops focus (no dual-slot HLS conflict)**: restricted active Usher HLS sessions to **strictly one slot** (the active Drops-focused slot) while the secondary slot earns 100% of channel points & chests via Spade (`hidden: true` whenever the other slot holds active Drops), preventing Twitch's single-stream Drops tracker from stalling on dual concurrent video streams.
  - **Authenticated `PlaybackAccessToken` `user_id` verification**: switched the persisted operation name to `"PlaybackAccessToken"`, inspected the signed JSON inside `streamPlaybackAccessToken.value` to verify `user_id` is genuinely populated (non-`null`) and `!authorization.forbidden`, automatically retrying across compatible `Client-Id` profiles (`Android`, `Session`, `Web`) if a profile yields an anonymous (`user_id: null`) token, and logging an explicit warning if authentication fails.
  - **`DropCurrentSessionContext`, persisted Drops GQL hashes & clean EN/FR diagnostics**: added 60-second `DropCurrentSessionContext` polling for the active Drops slot (updating `state.drops` live even when Hermes misses a push and surfacing a TV/Console token hint if Twitch returns `null`), upgraded Drops queries (`Inventory`, `ViewerDropsDashboard`, `DropCampaignDetails`, `DropsHighlightService_AvailableDrops`) to persisted queries with inline fallback, stopped silently swallowing `DropsHighlightService_AvailableDrops` errors, removed mismatched `Authorization`/`Client-Id` headers from Spade POSTs, and added `is_live: true` + `client_time` to `minute-watched`.
- **Lightweight Usher HLS Video Heartbeat (`HEAD` on `.ts`/`.m4s` Segments), Linked Spade `play_session_id` & Hermes 45s Keepalive**:
  - Added a zero-bandwidth HLS module (`src-tauri/src/twitch/hls.rs`) that fetches authenticated `PlaybackAccessToken_Template` (`value` + `signature`), opens the Twitch Usher master `.m3u8` (`usher.ttvnw.net`) with a unique 32-char hex `play_session_id`, selects the lowest-`BANDWIDTH` variant (`audio_only` / `160p30`), and sends a `HEAD` request (0 video bytes downloaded) on the latest segment every **15 seconds** (auto-renewing on `401`/`403`/`404` and logging `[Drops HLS]` validation in the Logs tab).
  - Linked each slot's exact Usher `play_session_id`, `player_backend: "mediaplayer"`, `content_mode: "live"`, selected `quality`, and `viewport_width`/`viewport_height` (`1280×720`) into Spade `minute-watched`, isolated `client_session_id`/`page_session_id`/`play_session_id` per slot, and staggered Slot 1 and Slot 2 Spade heartbeats by **15 seconds**.
  - Tightened Hermes v1 keepalive silence watchdog to **45 seconds** with automatic exponential-backoff reconnection and re-subscription to `user-drop-events.<user_id>`, logged connect/reconnect events in the Logs tab, and tightened Drops inventory polling (`Inventory` + `ViewerDropsDashboard` via Android `Client-Id`) to every **2 minutes**.
- **Spade Drops `client_id` Console/TV Override, Atomic `PlaybackAccessToken_Template` Deduplication & No-Campaign Notice**:
  - Never injects a TV/Console OAuth `client_id` (`ue6666qo983tsx6so1t0vnawi233wa`, excluded by Twitch from Drops) into Spade `minute-watched` payloads or headers: always enforces the official Twitch Web `client_id` (`kimne78kx3ncx6brgo4mv6wki5h1ko`) consistent with `"platform": "web"` / `"player": "site"`, and logs an explicit notice when a TV/Console token is detected.
  - Made `PlaybackAccessToken_Template` per-`(channel, broadcast_id)` deduplication atomic before awaiting network I/O so concurrent triggers never invoke it twice in a row for the same broadcast.
  - Added a clear localized notice in the **Drops** tab and Logs whenever an actively watched slot has no active Drop campaign returned by `DropsHighlightService_AvailableDrops`.
- **Drops GraphQL `IntegrityCheckFailed` Bypass (Android `Client-Id`), `PlaybackAccessToken_Template` `platform` Variable & Error Log Deduplication**:
  - Switched all Drops GraphQL operations (`ViewerDropsDashboard`, `Inventory`, `DropCampaignDetails`, `DropsHighlightService_AvailableDrops`, `DropsPage_ClaimDropRewards`) to Twitch's Android mobile `Client-Id` (`kd1unb4b3q4t58fwlpcbzcbnm76a8fp`) paired with a matching Android Twitch `User-Agent` (without Web `Origin`/`Referer`/`Client-Integrity` headers), plus a global automatic single retry on Android whenever any non-Android GraphQL call returns `failed integrity check` / `IntegrityCheckFailed`.
  - Added the mandatory `"platform": "web"` variable (alongside `isLive`, `login`, `isVod`, `vodID`, `playerType`) to `PlaybackAccessToken_Template` (both persisted and inline fallback) and verified both `value` and `signature` before Spade `minute-watched` heartbeats.
  - Eliminated duplicate `[GraphQL]` + `[Drops]` log entries for the same failure, added 30-second deduplication for identical error logs, and introduced a single-flight + 10-second cooldown guard on `refresh_drops_and_autoclaim` (bypassed on manual **Refresh Drops**) to prevent back-to-back `ViewerDropsDashboard` bursts.
- **False "Account link required" warning on native Twitch Drops / badge campaigns**:
  - Replaced the naive `isAccountConnected == false` check with a strict explicit `requires_account_link: bool` flag in Rust (`gql.rs`, `scheduler.rs`, `engine/mod.rs`) that triggers **only** when all 4 conditions hold simultaneously: valid external `http(s)://` `accountLinkURL` (not pointing to `twitch.tv/drops`), campaign attached to an external game (`game.is_some()`), explicit `self.isAccountConnected == Some(false)`, and zero drops progressed or claimed in the campaign.
  - Removed false warning banners/indicators on native Twitch badges and games without external accounts while keeping the warning directly clickable (`accountLinkURL` via Tauri opener) with a localized EN/FR tooltip and a single de-duplicated log entry when linking is truly required.
- **TwitchDropsMiner-Aligned Spade `minute-watched`, `oauth2/validate` Diagnostics & Drops GraphQL `Client-Id`**:
  - **OAuth & Spade diagnostic logs**: logs the exact validated `client_id`, `login`, and `scopes` from `GET https://id.twitch.tv/oauth2/validate` on startup/sign-in (never printing the token), plus `[Spade Debug]` displaying the full decoded `minute-watched` JSON payload, `Content-Type` (`application/x-www-form-urlencoded`), and HTTP status on every slot start or channel/game/focus transition.
  - **Complete Spade `minute-watched` `properties` & `PlaybackAccessToken_Template`**: added all fields required by Twitch's Drops tracker (`client_id`, `platform: "web"`, `player: "site"`, `location: "channel"`, `domain`/`host`/`url`, `live`, `logged_in`, `is_authenticated`, `muted`, `hidden`, `tab_hidden`, string `user_id`/`login`/`broadcast_id`/`channel_id`/`channel`, `page_session_id`, `app_session_id`, `minutes_logged: 1`, and live `game`/`game_id` omitted only when `stream.game` is `null`), calls `PlaybackAccessToken_Template` before a slot's first beacon, and enforces a strict per-slot 60-second cadence (`>= 59s`, never sending duplicate minutes `< 58s` apart).
  - **Drops GraphQL Web `Client-Id` & session headers**: sends `Client-Id: kimne78kx3ncx6brgo4mv6wki5h1ko`, `X-Device-Id`, and `Client-Session-Id` on all Drops & Playback GraphQL operations (`Inventory`, `ViewerDropsDashboard`, `DropCampaignDetails`, `DropsHighlightService_AvailableDrops`, `DropsPage_ClaimDropRewards`, `PlaybackAccessToken_Template`), with explicit logging and automatic fallback on `PersistedQueryNotFound` or `401/403` `Client-Id` mismatches.

## [1.8.0] - 2026-12-07

### Added
- **Dual-Slot Drops Conflict Resolution & User Choice Banner**:
  - Automatic per-channel Drops eligibility detection via `DropsHighlightService_AvailableDrops` (`allow.isEnabled`, `allow.channels`, `self.isAccountConnected`, and `game: null` global badge campaigns) with immediate re-evaluation on slot changes, category switches, or stream offline events.
  - Action-required **Drops Conflict Banner** displayed in both the **Channels** and **Drops** tabs whenever Slot 1 and Slot 2 are both watching Drops-eligible streams simultaneously, letting the user choose which channel receives foreground Drops progress (`hidden: false`) while the secondary slot automatically switches to `hidden: true` to keep earning 100% of channel points & bonus chests without conflicting with Drops.
  - Clear **`DROPS ACTIVE`** / **`DROPS PAUSED (Points active)`** badges + 1-click **`Switch Drops here`** button on Slot cards, external account linking warnings (`isAccountConnected == false`) in the Drops tab and Logs, and a new **Drops conflict resolution** setting (`Ask me on every conflict` by default vs. `Automatically prioritize Slot 1`).

### Fixed
- **Spade `minute-watched` Drops Tracking & Hermes Drop Diagnostics**:
  - Aligned Spade requests with `Cookie: unique_id=<device_id>` alongside `X-Device-Id`, `Client-Id`, `Authorization`, `Origin`, `Referer`, and full `properties` (`player`, `location`, `live`, `muted`, `logged_in`, `hidden`, `channel`, `channel_id`, `broadcast_id`, `user_id`, `client_session_id`, `device_id`, plus live `game`/`game_id` refreshed automatically and omitted only for `game: null` badge campaigns).
  - Prevented raw `"Drops"` stream freeform tags from overwriting verified `has_active_drops` campaign eligibility, and added structured Spade slot logs (`[Spade] Slot X -> <channel> | broadcast_id=... | game="..." (...) | drops_focus=... | status=...`) plus explicit Hermes `drop-progress` / `drop-claim` logs in the Logs tab.

## [1.7.0] - 2026-12-07

### Added
- **Default English Discord Webhooks & Visual Message / Embed Editor with Live Preview**:
  - **Per-webhook language selector (`language`)**: defaults to clear natural **English (`en`)** across all 10 event presets (`Giveaway active on {channel}`, `Drop Claimed`, `Bonus Chest Claimed`, etc.), with optional **Français (`fr`)** or **Same as app (`app`)** modes.
  - **Per-event customizable templates (`WebhookEventTemplate`)**: fully backward-compatible JSON config allowing per-event customization of `content_template`, pure-text vs. embed mode (`use_embed`), clickable `embed_title`, `embed_description`, HEX `embed_color`, `embed_show_author` (with Twitch avatar), `embed_show_thumbnail`, `embed_footer`, `embed_timestamp`, and ordered inline/full-width `embed_fields`.
  - **Rust dynamic placeholder engine**: substitutes `{mention}` (with matching `allowed_mentions`), `{channel}`, `{channel_url}`, `{avatar_url}`, `{game}`, `{title}`, `{viewers}`, `{source}`, `{timestamp}`, plus event-specific `{keyword}`, `{confidence}`, `{author}`, `{message}`, `{points}`, `{total_points}`, `{raid_target}`, `{drop_name}`, `{campaign_name}`, and automatically strips empty lines/fields to prevent Discord `HTTP 400` rejections.
  - **Visual Message & Embed Editor + Live Discord Preview**: accessible from every webhook in Settings with clickable variable insertion pills, field manager (add/edit/inline/reorder/delete), **Reset to Default (EN)** button, faithful dark-theme Discord mockup preview, and **Send Test to Discord** sending the exact template currently being edited.

### Changed
- **Simplified 2-Slot Active Watching Management & Direct `CHAT` Status (Removed Per-Channel Mode Dropdown & "Waiting" State)**:
  - Simplified each channel to a single `enabled: bool` (**Active / Paused**) state with transparent migration of any legacy 3-state `mode` config (`paused` -> `enabled = false`, `watch_and_chat`/`chat_only` -> `enabled = true`).
  - Added direct live-channel dropdown selectors and 1-click **Release (`×`)** buttons inside both **Slot 1** and **Slot 2** cards in the top Active Watching banner (with automatic slot release in Manual mode if a stream goes offline, and immediate Spade switch onto the newly chosen channel while keeping the previous channel on IRC `CHAT`).
  - Removed the per-channel 3-state dropdown and the `"WAITING"` status completely: every channel card now displays strictly 4 clear states (**`SLOT 1`**, **`SLOT 2`**, **`CHAT`** for all other active channels online or offline, or **`PAUSED`**), paired with direct 1-click **`Slot 1`** / **`Slot 2`** buttons and a clean **Active / Paused** toggle.

## [1.6.0] - 2026-12-07

### Added
- **Explicit 2-Slot Active Watching Management UI & 3-State Channel Modes**:
  - **Active Watching Banner (`Active Watching (X / 2 slots)`)** at the top of the Channels tab displaying **Slot 1** and **Slot 2** side-by-side (avatar, streamer, category, `SUB` badge, `~XXX pts/h`, quick **Change / Assign / Release** buttons, or `"Free — Waiting for a stream"` empty state).
  - **Auto (Priorities) vs. Manual (Locked)** slot selection mode switcher: Auto fills Slot 1 and Slot 2 strictly with the first 2 eligible live channels in saved priority order (plus optional Drops / Sub / Watch Streak rules); Manual keeps manually assigned channels locked to Slot 1 and Slot 2 as long as they remain live.
  - **1-click "Watch" button** on every live non-watched channel card (immediately assigns to a free slot, or prompts **Put in Slot 1** / **Put in Slot 2** when both slots are occupied and switches Spade immediately without waiting for the next 60 s tick).
  - **3-state per-channel behavior selector**: `Watching + Chat` (default), `Chat only` (IRC giveaways/raids/3rd-party bot watchtime, never occupies a watching slot), and `Paused`, paired with exclusive status badges (`SLOT 1`, `SLOT 2`, `WAITING`, `CHAT ONLY`, `PAUSED`, `OFFLINE`).
- **Global GraphQL `HTTP 200` Error Interceptor & `DropCampaignDetails` Fallback**:
  - Automatically inspects every GraphQL response (single and batched) for JSON `"errors"` even on `HTTP 200 OK` and logs the exact operation name and error message directly to the Logs tab.
  - Added `DropCampaignDetails` fallback for active `ViewerDropsDashboard` campaigns missing `timeBasedDrops`, tightened Drops polling to every 3 minutes, and logged exact Slot 1 / Slot 2 transitions (`[Spade] Slot 1 -> <channel> (broadcast_id=...)`) plus first `HTTP 204 No Content` confirmation per broadcast.

### Fixed
- **Authenticated IRC presence & 3rd-party chat uptime (`!myuptime` / `!watchtime` stuck at 0 min)**:
  - Fixed IRC handshake order by sending `CAP REQ :twitch.tv/membership twitch.tv/tags twitch.tv/commands` before `PASS oauth:<token>` / `NICK <login>`, stripping any repeated `oauth:` prefixes, validating `chat:read` scope, and strictly waiting for Twitch's `:tmi.twitch.tv 001` Welcome before issuing any `JOIN` (preventing Twitch from silently dropping early burst `JOIN`s).
  - Replaced burst `JOIN` loops with a prioritized 650 ms spaced `JOIN` queue (Slot 1 & Slot 2 first -> other live channels -> offline `Chat only` and non-paused channels so watchtime starts at minute 0:00), and switched `irc_joined` from optimistic write-time toggling to **real Twitch presence confirmation** (`366` End of /NAMES or `USERSTATE`, with automatic 30 s retry, immediate `PING`/`PONG`, 5-minute inactivity reconnect, and `RECONNECT` handling).
  - Added clear Logs tab entries (`[IRC] Connected as <user>`, `[IRC] Joined channel: #<channel> (uptime & chat active)`, authentication/disconnect errors) and a discreet `IRC active` / `IRC joining...` status indicator on every non-paused channel card.
- **Watching slot #1 / #3 selection bug**: exposed `slot_1` and `slot_2` (`Option<String>` exact channel logins) directly from Rust as the single source of truth, fixed `select_watching_slots` to follow exact saved list order (`index 0` -> Slot 1, `index 1` -> Slot 2), prevented arbitrary `"Drops"` stream tags from hijacking slots when no real Drop campaign matches, and disabled default automatic Watch Streak displacement of Slot 2.

## [1.5.1] - 2026-12-07

### Fixed
- **Twitch Drops tracking, Badge Campaigns (`game: null`) & Auto-Claim pipeline**:
  - **Spade `minute-watched` hardening**: generates and persists stable 32-char `device_id` and `client_session_id` per session, sends full Twitch web headers (`Client-Id`, `X-Device-Id`, `Authorization`, `User-Agent`, `Origin`, `Referer`), refreshes live `broadcast_id` / `game` right before each heartbeat (catching stream restarts immediately), strictly omits `game` / `game_id` for no-game/badge streams instead of sending `"0"` or empty strings, strictly verifies HTTP `204 No Content`, and logs active Spade slots (`[Spade] Slot 1: <channel> (broadcast_id=...)`) and any non-204 errors in the Logs tab.
  - **Drops tab empty & badge campaigns (`game: null`)**: replaced rotated `PersistedQueryNotFound` hashes on `Inventory` and `ViewerDropsDashboard` with validated inline GraphQL queries (`#[serde(default)]` optional deserialization for `game`, `accountLinkURL`, `imageURL`, `timeBasedDrops`, `startAt`, `endAt`), added `channel.viewerDropCampaigns` fetching on live monitored channels, deduplicated & merged all active/in-progress campaigns (including `game: null` badge campaigns with localized `"Twitch"` / `"Événement Twitch"` fallback), added automatic initial Drops sync on login plus 4-minute periodic refresh, and surfaced all GraphQL/deserialization errors explicitly in the Logs tab.
  - **Hermes v1 real-time Drops & multi-tier Auto-Claim**: reloads the full Drops inventory automatically when `drop-progress` arrives for a new `drop_id` or reaches 100% without `dropInstanceID`, added inline GraphQL mutation fallback to `DropsPage_ClaimDropRewards` (whose persisted hash was rotated by Twitch), logs exact claimed badge/drop names and failures to the Logs tab, dispatches claimed badges to Discord webhooks, and triggers a follow-up inventory refresh after claiming so tier 2+ badge drops unlock immediately.

## [1.5.0] - 2026-12-07

### Added
- **Automatic Subscriber (Sub + Tier) detection, Active-Slot `~XXX pts/h` Estimate & Sub Slot Priority**:
  - **Zero-extra-request Sub & Tier detection**: automatically extracts subscription status and tier (`T1` `×1.2`, `T2` `×1.4`, `T3` `×2.0`) directly from existing GraphQL channel/points queries (`user.self.subscriptionBenefit { tier }` + `communityPoints.activeMultipliers`) and complements it in real time via IRCv3 `USERSTATE` (`subscriber=1`, `subscriber/` or `founder/` badges). Status and tier are persisted in `state_cache.json` so the badge remains visible even while channels are offline and updates automatically when a subscription renews or expires.
  - **Understated `SUB` / `SUB T1–T3` badge & quick `Sub` filter**: compact muted-gold pill shown next to the streamer's name with an EN/FR tooltip indicating the active points multiplier, plus a `Sub (N)` quick filter button in the Channels tab.
  - **Estimated hourly points (`~XXX pts/h`) strictly on active watching slots**: compact emerald pill displayed **only** on the active Tier 1 Spade watching channels (never on offline or IRC-only rows), dynamically accounting for Sub Tier multiplier and the `Auto-claim bonus chests` toggle (`~320` / `~384` / `~448` / `~640 pts/h` with chests; `~120` / `~144` / `~168` / `~240 pts/h` watching-only) with a full breakdown tooltip (excluding Watch Streaks & Raids).
  - **Prioritize Subscribed Channels setting (`prioritize_subscribed`)**: optional toggle in Settings (off by default) that prioritizes online subscribed channels on the 2 active Spade slots ranked by Tier (`T3 → T2 → T1`) then manual priority, while keeping Drops priority and temporary 7-minute Watch Streak loans intact.

## [1.4.1] - 2026-12-07

### Fixed
- **In-App Updater Windows `'\\'` Shell error**: sanitized all Windows executable and temp paths (`clean_windows_path`, stripping `\\?\` / `\\?\UNC\` extended prefixes and redundant `\\`), verified target file presence on disk before launch, and replaced the fragile inline `cmd.exe /C "... \"...\" ..."` invocation (whose MSVCRT `\"` escaping caused Windows Shell `Cannot find '\\'`) with a clean temporary `.cmd` helper invoked via `cmd.exe /D /C call` receiving `%1`/`%2` paths safely across both Installed (NSIS/MSI) and Portable self-update flows.

## [1.4.0] - 2026-12-07

### Added
- **Multi-Channel Discord Webhooks with Role Pings & Rich Embeds**:
  - Persistent `discord_webhooks` configuration supporting unlimited Discord webhooks with custom bot display name, per-webhook ON/OFF toggle, strict Discord URL validation, optional source filter (`All`, `Main channels only`, `Radar only`), and optional tag/category routing filters (e.g. `SOT` to separate `#giveaways-sot` from `#giveaways-general`).
  - Full event routing across **10 alert types** (`giveaway_detected`, `drop_claimed`, `bonus_chest_claimed`, `watch_streak`, `raid_joined`, `moment_claimed`, `channel_online`, `channel_offline`, `chat_mention`, `system_alert`), each with its own configurable ping (`None`, `@here`, `@everyone`, auto-formatted `<@&ROLE_ID>`, or `<@USER_ID>` placed outside the embed with `allowed_mentions`).
  - Dedicated pure-Rust async `tokio::sync::mpsc` dispatcher (`discord_webhook.rs`) active even when WebView2 is closed in the System Tray, with 500 ms per-webhook spacing, 30 s anti-duplicate cooldown, automatic HTTP `429 Too Many Requests` (`retry_after`) backoff, rich EN/FR localized embeds with color-coded sidebars and dynamic `<t:UNIX:R>` timestamps, and a 1-click **Test** command returning exact HTTP status.
  - **Whole-word `@username` chat mention detector** on authenticated main channels to alert when a streamer or giveaway bot announces your username in chat (`chat_mention`).
  - Clean **Discord Webhooks** management section and editor modal inside **Settings** (masked URLs with show/hide toggle, event & ping badges, Role ID helper tooltip, inline Test/Edit/Delete controls).

## [1.3.0] - 2026-12-07

### Added
- **In-App Updater with SHA-256 verification, 3-version mandatory policy & automatic Patch Notes**:
  - Dedicated Rust `updater` module checking official GitHub Releases 5 seconds after launch and every 6 hours in the background (with clickable Windows Toast notifications while minimized in the System Tray, plus manual **Check for updates** button in Settings).
  - Automatic detection of **Installed** (`-setup.exe` silent NSIS install + auto-relaunch) vs. **Portable** (`-portable.exe` safe `.old` rename swap + auto-cleanup on next launch) execution modes.
  - Mandatory cryptographic **SHA-256** verification against each release's `SHA256SUMS.txt` before applying any binary, with real-time download/verification progress bar and automatic deletion on mismatch.
  - **3-versions-behind rule**: 1–2 versions behind displays a dismissible top banner (**View release notes**, **Update now**, **Later**); 3+ versions behind opens a non-dismissible blocking modal that automatically downloads, verifies, and applies the update.
  - **Automatic Post-Update "What's New" modal**: displays formatted localized (EN/FR) Patch Notes automatically once after updating (`last_seen_version` persisted in config, with offline embedded changelog fallback and anytime reopen from Settings).

## [1.2.1] - 2026-12-07

### Added
- **Automated VirusTotal API v3 binary scanning in GitHub Actions releases**: `.github/workflows/release.yml` automatically uploads each built Windows binary (`-portable.exe`, `-setup.exe`, `.msi`) to VirusTotal using `secrets.VT_API_KEY` (with automatic `upload_url` support for files > 32 MB, 3-second spacing between uploads, and non-blocking graceful fallback if the secret is missing or VirusTotal returns an error) and populates clickable `[View scan]` links alongside SHA-256 hashes in the `## Checksums (SHA-256) & VirusTotal` release notes table.

## [1.2.0] - 2026-12-07

### Added
- **Independent Giveaway Radar (`justinfan` anonymous read-only IRC)**: dedicated **Giveaway Radar** tab powered by a pure-Rust sharded anonymous WebSocket pool (`PASS SCHMOOPIIE`, `NICK justinfanXXXXX`, ~85 live channels per socket, 16 `JOIN`s / 10s throttle, configurable global cap of 150–300 simultaneous live channels, 0 `PRIVMSG` ever sent, independent ON/OFF toggle, active even when WebView2 is closed in the System Tray).
- **Radar Source A — Personal Lists, Bulk `.txt` Import & Tags**: separate `radar.channels` config with native `.txt` picker or paste modal, automatic cleanup (`@`, Twitch URLs, duplicates, invalid logins), smart filename auto-tag (e.g. `SOT.txt` -> `SOT`), tag filter bar, live-only toggle, paginated rendering for 300+ channels, bulk tag actions (enable/disable/rename/delete), and lightweight public GQL batch live checks (chunks of 30 every 2m30s, zero channel-points overhead).
- **Radar Source B — Automatic Twitch Category Scanner**: search & monitor Twitch game categories (e.g. *Sea of Thieves*) via public GQL every 4 minutes with configurable language filters (`All`, `FR`, `EN`, custom ISO codes), viewer range (`min_viewers` / `max_viewers`), optional title keywords, and per-category channel limit (default 50, max 150).
- **Giveaway Detector v2 (Commands `!` + Plain Words without `!`)**: 5 anti-false-positive safeguards for plain isolated words — native IRCv3 `emotes=` filtering, strict single alphanumeric token (`2–24` chars), independent threshold/window (`12` unique users / `35s`), pre-populated editable EN/FR stopwords list, and 3-minute **Mod / Streamer / Bot announcement context boost** (lowering threshold to `7` unique users + high-confidence badge), plus editable **Priority Keywords** whitelist and separate `auto_send_plain_words` safety toggle (disabled by default on main channels).
- **Persistent Radar Alerts Feed & 1-Click Ignore**: Rust 100-alert ring buffer preserved while in System Tray, confidence & source badges, clickable Windows Toast notifications (`Radar · <source>`), direct **Open on Twitch** button, and 1-click **Ignore this word** button adding false positives straight to exclusions.

## [1.1.0] - 2026-12-07

### Added
- **Zero-overhead per-channel watch timer**: backend stores only lightweight Unix timestamps (`watching_since`, `irc_since`) and accumulated session seconds (0 background per-second timers in System Tray); the UI renders live elapsed durations (`14m 20s` / `01:14:20`) separately for Active Watching and IRC Chat Presence only while the window is open.
- Dedicated `get_logs` Tauri command, **System** log filter tab, and diagnostic engine logs for active slot start/stop, Spade `minute-watched` heartbeats (`HTTP 204` or detailed error), and GraphQL points balance deltas (`+X pts`).
- Automatic active-channel points & bonus chest GraphQL refresh triggered immediately whenever the window is reopened from the System Tray.
- **Built-in English / French (EN / FR) localization**: automatic Windows OS locale detection (`auto`, `en`, `fr`) with an instant Language switcher in Settings (zero restart required), zero-dependency typed frontend dictionaries (`src/i18n/`), and zero-overhead Rust backend i18n (`src-tauri/src/i18n.rs`) covering 100% of the UI, System Tray menu & tooltip, native clickable Windows Toast notifications, activity logs, and error messages.
- **Watch Streak Priority** (`prioritize_watch_streaks`, enabled by default in Settings): when all active Spade slots are occupied and another enabled channel goes live, the scheduler temporarily lends 1 non-Drops slot for **7 minutes** (once per live broadcast session) to validate its Twitch Watch Streak (+300 to +450 pts), then automatically restores the slot to the previous priority channel without ever interrupting an active Twitch Drop.
- Live `Watch Streak (X/7 min)` badge on channel rows while a Watch Streak slot loan is in progress.
- Lightweight batched GraphQL fallback (`ChannelPointsContext`) polling active watching channels every **2 min 30s** to detect and claim bonus chests (`availableClaim.id`) even if a real-time WebSocket event is missed.
- Inline GraphQL mutation fallback for `ClaimCommunityPoints` in case Twitch rotates the persisted query hash.
- Bilingual project documentation and workflow (`README.md` / `README.fr.md`, `CHANGELOG.md` / `CHANGELOG.fr.md`, `AGENTS.md`, bilingual `LICENSE`, and changelog-driven GitHub Actions release notes).

### Changed
- Bonus chest auto-claim logs now use the unified format `[Bonus] +50 pts claimed on <channel>`, and claim failures are surfaced directly in the Logs tab.
- License updated to bilingual **All Rights Reserved** (public source for transparency and personal use only; copying, modification, redistribution, commercial use, and resale strictly prohibited).

### Fixed
- **Hardened auto-join Raids pipeline**: Hermes v1 now subscribes to `raid.<channel_id>` (and moments) exclusively for enabled **live** channels and automatically unsubscribes when a channel goes offline, is disabled, or the engine is paused; `JoinRaid` now validates GraphQL responses with an automatic inline mutation fallback (`mutation JoinRaid($input: JoinRaidInput!)`) if the persisted query hash fails, deduplicates repeated `raid_update_v2` countdown frames by `raidID`, works across all enabled live channels (not just the 2 Spade slots), and logs bilingual EN/FR `[Raid]` success (`[Raid] Joined raid from <source> to <target>.`) and failure entries directly in the Logs tab.
- **Critical Spade URL discovery bug**: `spade.rs` previously matched the JavaScript reference `window.__twilightSettings.spade_url` inside Twitch HTML and cached `https://gql.twitch.tv/gql` as the Spade endpoint, causing all `minute-watched` heartbeats to fail silently (`HTTP 400`) and stalling channel points. Extraction now strictly matches JSON `"spade_url":"https://..."` inside `settings.<hash>.js` (resolving `https://spade.twitch.tv/track`, `HTTP 204`), rejects `gql.twitch.tv`, clears cache on any non-2xx error, and surfaces all Spade/GraphQL errors in the Logs tab.
- Replaced deprecated `stream.tags` with `stream.freeformTags` in batched GraphQL channel queries.
- Added an explicit Hermes v1 `authenticate` frame after `welcome` before subscribing to authenticated user topics (`community-points-user-v1`, `user-drop-events`) to improve real-time bonus chest and points event delivery.

## [1.0.0] - 2026-12-06

### Added
- Initial Windows release built with **Rust + Tauri v2 + Svelte 5** (zero video player, zero Electron/headless browser).
- **2-tier multi-channel architecture**:
  - **Tier 1 — Active Watching (Spade `minute-watched`)**: capped at 2 concurrent slots by default (Twitch channel points limit, prioritizing 1 active Drops campaign at a time) with automatic priority rotation and per-channel watch-time goals.
  - **Tier 2 — Multiplexed IRC Chat Presence**: single WebSocket connection (`wss://irc-ws.chat.twitch.tv:443`) joining all enabled live channels simultaneously for third-party bot watchtime (StreamElements, Wizebot, Streamlabs…) and automatically parting when channels go offline.
- Real-time monitoring via **Twitch Hermes WebSocket** and batched **GraphQL** (including permanent channel points display even for offline channels).
- Automatic harvesting of channel points, bonus chests (+50 pts), Twitch Drops Auto-Claim, and optional Raids / Moments toggles.
- **IRC Giveaway Detector & Clickable Windows Toast Notifications**: sliding window on unique users (`8` users / `45s` by default), editable blacklist, per-channel/command cooldown (`15 min`), optional chat auto-send (disabled by default) with human jitter (`2–7s`), IRC `NOTICE` error handling, and native clickable Windows Toast notifications opening `https://twitch.tv/<channel>`.
- Secure Twitch authentication via **OAuth Device Code Flow** (`twitch.tv/activate`, with optional custom Client-ID) and guaranteed fallback via browser `auth-token` cookie import with GQL `currentUser` validation, stored encrypted in **Windows Credential Manager**.
- Low-footprint **System Tray** integration: closing the window (`X`) destroys WebView2 to release GPU RAM while keeping the Rust engine running in the background, with Windows autostart and JSON config Import/Export.
- Automated Windows build and release pipeline on **GitHub Actions** with `SHA256SUMS.txt`.

[Unreleased]: https://github.com/sonny3828/TwitchViewer/compare/v1.12.1...HEAD
[1.12.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.12.0...v1.12.1
[1.12.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.11.1...v1.12.0
[1.11.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.11.0...v1.11.1
[1.11.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.10.1...v1.11.0
[1.10.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.10.0...v1.10.1
[1.10.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.9.1...v1.10.0
[1.9.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.9.0...v1.9.1
[1.9.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.8.0...v1.9.0
[1.8.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.7.0...v1.8.0
[1.7.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.6.0...v1.7.0
[1.6.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.5.1...v1.6.0
[1.5.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.5.0...v1.5.1
[1.5.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.4.1...v1.5.0
[1.4.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.4.0...v1.4.1
[1.4.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.2.1...v1.3.0
[1.2.1]: https://github.com/sonny3828/TwitchViewer/compare/v1.2.0...v1.2.1
[1.2.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/sonny3828/TwitchViewer/releases/tag/v1.0.0
