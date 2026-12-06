---
trigger: always_on
description: Enforces TwitchViewer development, bilingual EN/FR documentation, security audit, and release rules defined in AGENTS.md.
---

# TwitchViewer Workspace Rules

Always follow the complete project policy defined in `AGENTS.md` at the repository root:

1. **No automatic releases**: Never bump versions (`Cargo.toml`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `package.json`), never create `v*` Git tags, and never trigger a release unless the user explicitly asks to publish a specific release `vX.Y.Z`.
2. **Conventional Commits**: Always use `feat:`, `fix:`, `perf:`, `refactor:`, `docs:`, `chore:` (and `release:` strictly during an explicitly authorized release).
3. **Bilingual EN + FR synchronization (Docs + In-Code i18n)**:
   - **Zero hardcoded strings in code**: every new UI element, setting, badge, log, System Tray item, error message, or Windows Toast notification must be added to both `src/i18n/en.ts` + `src/i18n/fr.ts` and/or `src-tauri/src/i18n.rs`, with strict key parity verified before commit.
   - Record every notable change simultaneously under `## [Unreleased]` in both `CHANGELOG.md` (`Added`/`Changed`/`Fixed`) and `CHANGELOG.fr.md` (`Ajouts`/`Modifications`/`Corrections`).
   - Update `README.md` (EN) and `README.fr.md` (FR) simultaneously for any new feature, setting, or completed Roadmap item.
4. **Security check before every commit**: Always verify `git status` so no OAuth token, `auth-token` cookie, `.env`, local config (`config.json`, `state_cache.json`, `stats.json`), database, or log file is ever committed.
5. **Release checklist**: Only when explicitly requested, follow Section 6 of `AGENTS.md` (SemVer -> promote `[Unreleased]` in both changelogs -> align versions -> local compile/test checks -> `release: vX.Y.Z` commit -> annotated tag -> `git push origin HEAD && git push origin vX.Y.Z`).
