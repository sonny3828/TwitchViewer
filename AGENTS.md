# TwitchViewer — Development, Documentation & Release Rules (`AGENTS.md`)

These rules apply unconditionally to **every future coding session** in this repository.

---

## 1. Strict Prohibition of Automatic Releases

- After implementing any bug fix, optimization, refactoring, or new feature:
  - **NEVER** bump the version number in `Cargo.toml`, `src-tauri/Cargo.toml`, `src-tauri/tauri.conf.json`, `package.json`, or `package-lock.json`.
  - **NEVER** create or push a Git tag matching `v*`.
  - **NEVER** trigger or publish a GitHub Release automatically.
- You may *suggest* preparing a release when a major change lands, but you must **always wait for explicit user authorization** (e.g., *"publie la release vX.Y.Z"* / *"publish release vX.Y.Z"*).

---

## 2. Conventional Commits (Mandatory)

Every commit message must strictly follow the [Conventional Commits](https://www.conventionalcommits.org/) prefix format:

- `feat:` — new user-facing feature
- `fix:` — bug fix
- `perf:` — performance / RAM / CPU optimization
- `refactor:` — internal restructuring without behavior change
- `docs:` — documentation, changelogs, README, workflow rules
- `chore:` — tooling, CI, dependencies, license, maintenance
- `release:` — dedicated version bump commit (`release: vX.Y.Z`), **only** during an explicitly requested release

---

## 3. Mandatory Bilingual Synchronization (EN + FR)

English (`README.md`, `CHANGELOG.md`) is the default GitHub landing language; French (`README.fr.md`, `CHANGELOG.fr.md`) is kept strictly in sync at all times.

1. **Changelogs (`CHANGELOG.md` & `CHANGELOG.fr.md`)**:
   - Every notable change (feature, fix, UI change, behavior change) must be added **simultaneously** under `## [Unreleased]` in **both** `CHANGELOG.md` (`Added` / `Changed` / `Fixed`) and `CHANGELOG.fr.md` (`Ajouts` / `Modifications` / `Corrections`).
2. **READMEs (`README.md` & `README.fr.md`)**:
   - Any new user-visible feature, new setting, architectural change, or Roadmap progress must be updated **simultaneously** in **both** `README.md` and `README.fr.md` (including checking off `- [x]` any completed Roadmap item).
3. **Internal links & relative paths**:
   - Both READMEs and both Changelogs live at the repository root so relative paths to `docs/screenshots/`, `LICENSE`, and changelogs remain identical.

---

## 4. Mandatory In-Code Internationalization (i18n EN / FR)

Every user-facing string inside the application itself must be natively bilingual (**English + French**) with zero heavy dependencies:

1. **Zero hardcoded UI/backend strings**:
   - Any new feature, button, tab, setting, badge, tooltip, status label, user-facing log, System Tray menu item, error message, or Windows Toast notification **must** go through the Frontend i18n dictionaries (`src/i18n/en.ts` + `src/i18n/fr.ts` via `t(...)`) and/or the Backend Rust i18n module (`src-tauri/src/i18n.rs`).
2. **Simultaneous EN + FR updates across code AND docs**:
   - Every time a feature or change is implemented, add both English and French translations in the codebase **at the same time** as updating `CHANGELOG.md` / `CHANGELOG.fr.md` and `README.md` / `README.fr.md`, without waiting to be asked.
3. **Strict key parity before every commit**:
   - Verify that `src/i18n/en.ts` and `src/i18n/fr.ts` have strictly identical key sets (zero missing or orphaned keys) and that `npm run check` passes cleanly.

---

## 5. Mandatory Pre-Commit Security Audit

Before **every** `git commit`:
1. Run `git status` and inspect every staged/untracked file.
2. Verify that **no sensitive or local runtime file** is ever staged or committed:
   - No OAuth tokens, refresh tokens, or Twitch `auth-token` cookies
   - No `.env*`, `config.json`, `state_cache.json`, `stats.json`, `*.db`, `*.sqlite*`, `*.log`, `*.bak`, `*.tmp`
   - No build artifacts (`target/`, `src-tauri/target/`, `node_modules/`, `dist/`)
3. Verify compilation cleanly (`cargo check --manifest-path src-tauri/Cargo.toml`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `npm run check`) whenever Rust or frontend source code was modified.

---

## 6. Strict Release Procedure (ONLY on explicit user command)

Execute this exact procedure **only** when the user explicitly asks to publish `vX.Y.Z`:

1. **Follow SemVer**:
   - `v1.0.x` — bug fixes (`fix`)
   - `v1.x.0` — backward-compatible new features (`feat`)
   - `vX.0.0` — major / breaking changes
2. **Promote `## [Unreleased]` in both Changelogs**:
   - Move the items under `## [Unreleased]` into a new `## [X.Y.Z] - YYYY-MM-DD` section in **both** `CHANGELOG.md` and `CHANGELOG.fr.md`.
   - Leave a clean empty `## [Unreleased]` section at the top of both files.
   - Update the GitHub comparison links at the bottom of both files (`[Unreleased]` and `[X.Y.Z]`).
3. **Align version `X.Y.Z` everywhere**:
   - `src-tauri/Cargo.toml` (and root `Cargo.toml` if present)
   - `src-tauri/tauri.conf.json`
   - `package.json` (and sync `package-lock.json` / `src-tauri/Cargo.lock`)
4. **Local verification**:
   - Run `npm run check`, `npm run build`, `cargo check --manifest-path src-tauri/Cargo.toml`, and `cargo test --manifest-path src-tauri/Cargo.toml`.
   - Inspect `git status` for sensitive files.
5. **Commit, tag, and push**:
   - Commit: `git commit -m "release: vX.Y.Z"`
   - Annotated tag: `git tag -a vX.Y.Z -m "TwitchViewer vX.Y.Z"`
   - Push main branch and tag to trigger GitHub Actions:
     ```powershell
     git push origin HEAD && git push origin vX.Y.Z
     ```
