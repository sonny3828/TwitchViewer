**English** · [Français](CHANGELOG.fr.md)

# Changelog

All notable changes to **TwitchViewer** are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [Unreleased]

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

[Unreleased]: https://github.com/sonny3828/TwitchViewer/compare/v1.1.0...HEAD
[1.1.0]: https://github.com/sonny3828/TwitchViewer/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/sonny3828/TwitchViewer/releases/tag/v1.0.0
