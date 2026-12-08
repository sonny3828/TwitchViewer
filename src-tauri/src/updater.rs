use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use crate::discord_webhook::{DiscordDispatchEvent, DiscordEventSource};
use crate::error::{AppError, AppResult};
use crate::i18n;
use crate::models::config::WebhookEventType;
use crate::models::events::{
    LogAddedPayload, UpdateAvailablePayload, UpdateProgressPayload, EVENT_LOG_ADDED,
    EVENT_STATE_CHANGED, EVENT_UPDATE_AVAILABLE, EVENT_UPDATE_PROGRESS,
};
use crate::models::state::{LogCategory, LogEntry};
use crate::runtime::{emit_if_window_open, RuntimeContext};
use crate::system::notifications::send_clickable_url_toast;
use crate::system::tray::MAIN_WINDOW_LABEL;
use tauri::Manager;

pub const GITHUB_OWNER: &str = "sonny3828";
pub const GITHUB_REPO: &str = "TwitchViewer";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

const PENDING_PATCH_NOTES_FILE: &str = "pending_patch_notes.json";
const EMBEDDED_CHANGELOG_EN: &str = include_str!("../../CHANGELOG.md");
const EMBEDDED_CHANGELOG_FR: &str = include_str!("../../CHANGELOG.fr.md");

const INITIAL_CHECK_DELAY_SECS: u64 = 5;
const PERIODIC_CHECK_INTERVAL_SECS: u64 = 6 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallMode {
    Installed,
    Portable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub tag_name: String,
    pub versions_behind: usize,
    pub mandatory: bool,
    pub install_mode: InstallMode,
    pub asset_name: String,
    pub asset_download_url: String,
    pub asset_size: u64,
    pub sha256sums_url: Option<String>,
    pub release_url: String,
    pub published_at: Option<String>,
    pub raw_body: String,
    pub notes_en: String,
    pub notes_fr: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PatchNotesPayload {
    pub version: String,
    pub notes_en: String,
    pub notes_fr: String,
    pub release_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdaterStatusSnapshot {
    pub current_version: String,
    pub install_mode: InstallMode,
    pub update_info: Option<UpdateInfo>,
    pub update_in_progress: bool,
    pub pending_whats_new: Option<PatchNotesPayload>,
    pub last_checked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl SemVer {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim().trim_start_matches(['v', 'V']);
        // Strip any pre-release/build suffix (e.g. "1.2.3-beta.1")
        let core = trimmed.split(['-', '+']).next()?;
        let mut parts = core.split('.');
        let major = parts.next()?.parse::<u64>().ok()?;
        let minor = parts.next()?.parse::<u64>().ok()?;
        let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Strips Windows extended-length UNC prefixes (`\\?\` and `\\?\UNC\`) and normalizes
/// redundant duplicate backslashes so paths work safely with `Command`, batch scripts, and logs.
pub fn clean_windows_path(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let stripped = if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(local) = raw.strip_prefix(r"\\?\") {
        local.to_string()
    } else {
        raw.into_owned()
    };

    // Collapse redundant double backslashes while preserving any leading `\\` network share prefix
    let cleaned = if let Some(rest) = stripped.strip_prefix(r"\\") {
        let mut norm = rest.to_string();
        while norm.contains(r"\\") {
            norm = norm.replace(r"\\", r"\");
        }
        format!(r"\\{norm}")
    } else {
        let mut norm = stripped;
        while norm.contains(r"\\") {
            norm = norm.replace(r"\\", r"\");
        }
        norm
    };

    PathBuf::from(cleaned)
}

/// Detects whether the current executable runs from a standard Windows installation
/// directory (`AppData\Local\Programs`, `Program Files`, or alongside an NSIS uninstaller)
/// versus standalone portable mode.
pub fn detect_install_mode() -> InstallMode {
    let Ok(exe_path) = std::env::current_exe() else {
        return InstallMode::Portable;
    };
    let clean = clean_windows_path(&exe_path);
    detect_install_mode_for_path(&clean)
}

pub fn detect_install_mode_for_path(exe_path: &Path) -> InstallMode {
    let clean = clean_windows_path(exe_path);
    let lower = clean.to_string_lossy().to_lowercase();
    if lower.contains(r"\appdata\local\programs\")
        || lower.contains(r"\program files\")
        || lower.contains(r"\program files (x86)\")
    {
        return InstallMode::Installed;
    }
    if let Some(dir) = clean.parent() {
        if dir.join("uninstall.exe").exists() || dir.join("Uninstall.exe").exists() {
            return InstallMode::Installed;
        }
    }
    InstallMode::Portable
}

/// Cleans up any leftover `*.exe.old` (Windows) or `<current_exe>.old` (Linux/macOS)
/// left behind by a previous portable/headless self-update.
pub fn cleanup_old_portable_binaries() {
    let Ok(exe_path) = std::env::current_exe() else {
        return;
    };
    let clean_exe = clean_windows_path(&exe_path);
    let own_old_name = clean_exe
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| format!("{n}.old"));
    let Some(dir) = clean_exe.parent() else {
        return;
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            let is_win_old = name.to_lowercase().ends_with(".exe.old");
            let is_own_old = own_old_name.as_deref() == Some(name);
            if is_win_old || is_own_old {
                if let Err(err) = fs::remove_file(&path) {
                    tracing::debug!("Could not remove old portable binary {:?}: {err}", path);
                } else {
                    tracing::info!("Cleaned up previous portable binary: {:?}", path);
                }
            }
        }
    }
}

/// Loads saved Patch Notes written right before an in-app update restart, if they match `version`.
pub fn load_saved_patch_notes(base_dir: &Path, version: &str) -> Option<PatchNotesPayload> {
    let path = base_dir.join(PENDING_PATCH_NOTES_FILE);
    let raw = fs::read_to_string(&path).ok()?;
    let payload: PatchNotesPayload = serde_json::from_str(&raw).ok()?;
    if payload.version.trim_start_matches('v') == version.trim_start_matches('v') {
        Some(payload)
    } else {
        None
    }
}

pub fn save_pending_patch_notes(base_dir: &Path, payload: &PatchNotesPayload) -> AppResult<()> {
    let path = base_dir.join(PENDING_PATCH_NOTES_FILE);
    let bytes = serde_json::to_vec_pretty(payload)?;
    fs::write(path, bytes)?;
    Ok(())
}

pub fn clear_saved_patch_notes(base_dir: &Path) {
    let path = base_dir.join(PENDING_PATCH_NOTES_FILE);
    let _ = fs::remove_file(path);
}

/// Builds Patch Notes for `CURRENT_VERSION`, preferring locally saved GitHub release notes
/// and falling back to the embedded EN/FR changelogs when offline.
pub fn build_current_version_patch_notes(base_dir: &Path) -> PatchNotesPayload {
    if let Some(saved) = load_saved_patch_notes(base_dir, CURRENT_VERSION) {
        return saved;
    }
    let notes_en = extract_changelog_section(EMBEDDED_CHANGELOG_EN, CURRENT_VERSION)
        .unwrap_or_else(|| format!("TwitchViewer v{CURRENT_VERSION}"));
    let notes_fr = extract_changelog_section(EMBEDDED_CHANGELOG_FR, CURRENT_VERSION)
        .unwrap_or_else(|| format!("TwitchViewer v{CURRENT_VERSION}"));
    PatchNotesPayload {
        version: CURRENT_VERSION.to_string(),
        notes_en,
        notes_fr,
        release_url: format!(
            "https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases/tag/v{CURRENT_VERSION}"
        ),
    }
}

/// Spawns the non-blocking background updater loop (works in both Desktop & `--headless` modes):
/// - First check 5 seconds after launch
/// - Periodic re-checks every 6 hours
pub fn spawn_updater_task(ctx: RuntimeContext) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(INITIAL_CHECK_DELAY_SECS)).await;
        let _ = check_for_updates_internal(&ctx, false).await;

        let mut interval = tokio::time::interval(Duration::from_secs(PERIODIC_CHECK_INTERVAL_SECS));
        interval.tick().await; // consume immediate first tick
        loop {
            interval.tick().await;
            let _ = check_for_updates_internal(&ctx, false).await;
        }
    });
}

/// Queries GitHub Releases API, computes exact `versions_behind`, updates AppState,
/// emits `EVENT_UPDATE_AVAILABLE` (Desktop WebView + SSE Web UI), or sends a clickable Windows Toast if minimized in Tray.
pub async fn check_for_updates_internal(
    ctx: &RuntimeContext,
    manual: bool,
) -> AppResult<Option<UpdateInfo>> {
    let state = ctx.state();
    let lang = state.lang();
    let url = format!(
        "https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases?per_page=20"
    );

    let resp = state
        .http
        .get(&url)
        .header("User-Agent", "TwitchViewer")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await;

    let releases: Vec<GithubRelease> = match resp {
        Ok(r) if r.status().is_success() => r.json::<Vec<GithubRelease>>().await?,
        Ok(r) => {
            let status = r.status();
            let err_msg = i18n::err_update_github_http(lang, status.as_u16());
            if manual {
                push_updater_log(
                    ctx,
                    LogCategory::Error,
                    i18n::log_update_check_failed(lang, &err_msg),
                )
                .await;
            }
            return Err(AppError::System(err_msg));
        }
        Err(err) => {
            let err_str = err.to_string();
            if manual {
                push_updater_log(
                    ctx,
                    LogCategory::Error,
                    i18n::log_update_check_failed(lang, &err_str),
                )
                .await;
            }
            return Err(AppError::Http(err));
        }
    };

    *state.updater_last_checked_at.write().await = Some(Utc::now());

    let current_ver = SemVer::parse(CURRENT_VERSION).unwrap_or(SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    });
    let install_mode = detect_install_mode();

    let stable_releases: Vec<(SemVer, &GithubRelease)> = releases
        .iter()
        .filter(|r| !r.draft && !r.prerelease)
        .filter_map(|r| SemVer::parse(&r.tag_name).map(|v| (v, r)))
        .collect();

    let mut newer_versions: BTreeSet<SemVer> = BTreeSet::new();
    let mut latest_pair: Option<(SemVer, &GithubRelease)> = None;
    let mut current_found_in_list = false;

    for (ver, rel) in &stable_releases {
        if *ver == current_ver {
            current_found_in_list = true;
        }
        if *ver > current_ver {
            newer_versions.insert(*ver);
            match latest_pair {
                Some((best_v, _)) if *ver <= best_v => {}
                _ => latest_pair = Some((*ver, *rel)),
            }
        }
    }

    let Some((latest_ver, latest_rel)) = latest_pair else {
        *state.updater_info.write().await = None;
        if manual {
            push_updater_log(
                ctx,
                LogCategory::System,
                i18n::log_update_up_to_date(lang, CURRENT_VERSION),
            )
            .await;
        }
        emit_if_window_open(ctx, EVENT_STATE_CHANGED, ());
        return Ok(None);
    };

    let versions_behind = compute_versions_behind(
        current_ver,
        latest_ver,
        newer_versions.len(),
        current_found_in_list,
    );

    let is_linux = cfg!(target_os = "linux");
    let target_asset = pick_target_asset_for_platform(&latest_rel.assets, install_mode, is_linux)
        .ok_or_else(|| {
            AppError::System(i18n::err_update_asset_not_found(
                lang,
                &latest_rel.tag_name,
            ))
        })?;

    let sha256sums_url = pick_sha256sums_url_for_platform(&latest_rel.assets, is_linux);

    let raw_body = latest_rel.body.clone().unwrap_or_default();
    let (notes_en, notes_fr) = extract_bilingual_release_notes(&raw_body, &latest_rel.tag_name);

    let prev_latest = state
        .updater_info
        .read()
        .await
        .as_ref()
        .map(|u| u.latest_version.clone());

    let info = UpdateInfo {
        current_version: CURRENT_VERSION.to_string(),
        latest_version: format!("{}.{}.{}", latest_ver.major, latest_ver.minor, latest_ver.patch),
        tag_name: latest_rel.tag_name.clone(),
        versions_behind,
        mandatory: versions_behind >= 3,
        install_mode,
        asset_name: target_asset.name.clone(),
        asset_download_url: target_asset.browser_download_url.clone(),
        asset_size: target_asset.size,
        sha256sums_url,
        release_url: latest_rel.html_url.clone(),
        published_at: latest_rel.published_at.clone(),
        raw_body,
        notes_en,
        notes_fr,
    };

    *state.updater_info.write().await = Some(info.clone());

    let is_newly_discovered = prev_latest.as_deref() != Some(info.latest_version.as_str());
    if is_newly_discovered || manual {
        push_updater_log(
            ctx,
            LogCategory::System,
            i18n::log_update_available(
                lang,
                &info.current_version,
                &info.latest_version,
                info.versions_behind,
                info.mandatory,
            ),
        )
        .await;
    }

    emit_if_window_open(
        ctx,
        EVENT_UPDATE_AVAILABLE,
        UpdateAvailablePayload { info: info.clone() },
    );
    emit_if_window_open(ctx, EVENT_STATE_CHANGED, ());

    // If desktop window is closed in System Tray and this is a new update discovery, send clickable Windows Toast
    if is_newly_discovered {
        if let RuntimeContext::Desktop(app) = ctx {
            if app.get_webview_window(MAIN_WINDOW_LABEL).is_none() {
                let title = i18n::toast_update_title(lang, &info.latest_version, info.mandatory);
                let body = i18n::toast_update_body(lang, info.versions_behind, info.mandatory);
                let _ = send_clickable_url_toast(
                    &title,
                    &body,
                    Some(&info.release_url),
                    Some(i18n::toast_open_release(lang)),
                );
            }
        }
    }

    if is_newly_discovered {
        let mut d_ev = DiscordDispatchEvent::new(
            WebhookEventType::SystemAlert,
            DiscordEventSource::System,
        );
        d_ev.title_override = Some(i18n::toast_update_title(
            lang,
            &info.latest_version,
            info.mandatory,
        ));
        d_ev.description = Some(i18n::toast_update_body(
            lang,
            info.versions_behind,
            info.mandatory,
        ));
        d_ev.url_override = Some(info.release_url.clone());
        state.dispatch_discord(d_ev);
    }

    Ok(Some(info))
}

/// Computes exact `versions_behind`:
/// - Uses the exact count of published stable releases newer than `current`.
/// - If `current` is older than the 20 most recent releases (not found in the list),
///   falls back to the maximum of `counted_newer` and a conservative SemVer delta.
pub fn compute_versions_behind(
    current: SemVer,
    latest: SemVer,
    counted_newer: usize,
    current_found_in_list: bool,
) -> usize {
    if latest <= current {
        return 0;
    }
    if current_found_in_list {
        return counted_newer.max(1);
    }
    let semver_fallback = if latest.major > current.major {
        ((latest.major - current.major) * 10 + latest.minor + latest.patch) as usize
    } else if latest.minor > current.minor {
        ((latest.minor - current.minor) * 2 + latest.patch) as usize
    } else {
        (latest.patch - current.patch) as usize
    };
    counted_newer.max(semver_fallback).max(1)
}

fn pick_target_asset_for_platform(
    assets: &[GithubAsset],
    mode: InstallMode,
    is_linux: bool,
) -> Option<&GithubAsset> {
    if is_linux {
        return assets.iter().find(|a| {
            let low = a.name.to_lowercase();
            low.contains("-linux-x86_64")
                && !low.ends_with(".tar.gz")
                && !low.ends_with(".zip")
                && !low.ends_with(".txt")
                && !low.ends_with(".sha256")
                && !low.ends_with(".sig")
        });
    }
    match mode {
        InstallMode::Installed => assets
            .iter()
            .find(|a| a.name.to_lowercase().ends_with("-setup.exe"))
            .or_else(|| assets.iter().find(|a| a.name.to_lowercase().ends_with(".msi")))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_lowercase().ends_with("-portable.exe"))
            }),
        InstallMode::Portable => assets
            .iter()
            .find(|a| a.name.to_lowercase().ends_with("-portable.exe"))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.to_lowercase().ends_with("-setup.exe"))
            }),
    }
}

fn pick_sha256sums_url_for_platform(assets: &[GithubAsset], is_linux: bool) -> Option<String> {
    if is_linux {
        return assets
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS-linux.txt"))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
            })
            .map(|a| a.browser_download_url.clone());
    }
    assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
        .map(|a| a.browser_download_url.clone())
}

/// Downloads `SHA256SUMS.txt` / `SHA256SUMS-linux.txt` + target binary, verifies SHA-256 cryptographically,
/// persists Patch Notes for post-update display, applies the update (NSIS silent / Portable swap / Linux atomic exec),
/// and restarts seamlessly into the new version.
pub async fn download_and_install_update_internal(ctx: &RuntimeContext) -> AppResult<()> {
    let state = ctx.state();
    let lang = state.lang();

    if state
        .update_in_progress
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(());
    }

    let result = run_update_pipeline(ctx).await;

    if let Err(ref err) = result {
        state.update_in_progress.store(false, Ordering::SeqCst);
        let msg = err.to_string();
        emit_if_window_open(
            ctx,
            EVENT_UPDATE_PROGRESS,
            UpdateProgressPayload {
                stage: "error".to_string(),
                percent: 0,
                downloaded_bytes: 0,
                total_bytes: 0,
                error: Some(msg.clone()),
            },
        );
        push_updater_log(
            ctx,
            LogCategory::Error,
            i18n::log_update_failed(lang, &msg),
        )
        .await;
    }

    result
}

async fn run_update_pipeline(ctx: &RuntimeContext) -> AppResult<()> {
    let state = ctx.state();
    let lang = state.lang();

    let info = match state.updater_info.read().await.clone() {
        Some(i) => i,
        None => {
            check_for_updates_internal(ctx, true)
                .await?
                .ok_or_else(|| AppError::System(i18n::err_update_none_available(lang)))?
        }
    };

    emit_progress(ctx, "downloading", 0, 0, info.asset_size);

    // 1. Mandatory SHA256SUMS fetch & expected hash lookup
    let sums_url = info
        .sha256sums_url
        .as_deref()
        .ok_or_else(|| AppError::System(i18n::err_update_missing_checksums(lang)))?;

    let sums_resp = state
        .http
        .get(sums_url)
        .header("User-Agent", "TwitchViewer")
        .send()
        .await?;
    if !sums_resp.status().is_success() {
        return Err(AppError::System(i18n::err_update_missing_checksums(lang)));
    }
    let sums_text = sums_resp.text().await?;
    let expected_hash = parse_sha256sums_for_file(&sums_text, &info.asset_name)
        .ok_or_else(|| AppError::System(i18n::err_update_hash_not_listed(lang, &info.asset_name)))?;

    // 2. Stream download target binary into system temp directory while computing SHA-256
    let temp_dir = clean_windows_path(&std::env::temp_dir());
    let temp_path = clean_windows_path(&temp_dir.join(format!(
        "twitchviewer-update-{}-{}",
        info.latest_version, info.asset_name
    )));
    let _ = fs::remove_file(&temp_path);

    let bin_resp = state
        .http
        .get(&info.asset_download_url)
        .header("User-Agent", "TwitchViewer")
        .send()
        .await?;
    if !bin_resp.status().is_success() {
        return Err(AppError::System(i18n::err_update_download_http(
            lang,
            bin_resp.status().as_u16(),
        )));
    }

    let total_bytes = bin_resp.content_length().unwrap_or(info.asset_size);
    let mut file = File::create(&temp_path)?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut last_emitted_pct: u8 = 0;

    let mut stream = bin_resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(err) => {
                drop(file);
                let _ = fs::remove_file(&temp_path);
                return Err(AppError::Http(err));
            }
        };
        if let Err(err) = file.write_all(&chunk) {
            drop(file);
            let _ = fs::remove_file(&temp_path);
            return Err(AppError::Io(err));
        }
        hasher.update(&chunk);
        downloaded += chunk.len() as u64;

        let pct = if total_bytes > 0 {
            ((downloaded.saturating_mul(100)) / total_bytes).min(99) as u8
        } else {
            0
        };
        if pct >= last_emitted_pct.saturating_add(2) || pct == 99 {
            last_emitted_pct = pct;
            emit_progress(ctx, "downloading", pct, downloaded, total_bytes);
        }
    }
    file.flush()?;
    drop(file);

    // 3. Mandatory SHA-256 verification
    emit_progress(ctx, "verifying", 100, downloaded, total_bytes);
    let actual_hash = format!("{:x}", hasher.finalize());

    if !actual_hash.eq_ignore_ascii_case(&expected_hash) {
        let _ = fs::remove_file(&temp_path);
        return Err(AppError::System(i18n::err_update_sha_mismatch(
            lang,
            &expected_hash,
            &actual_hash,
        )));
    }

    // 4. Persist release notes locally & ensure last_seen_version reflects the old version
    let patch_notes = PatchNotesPayload {
        version: info.latest_version.clone(),
        notes_en: info.notes_en.clone(),
        notes_fr: info.notes_fr.clone(),
        release_url: info.release_url.clone(),
    };
    let _ = save_pending_patch_notes(state.storage.base_dir(), &patch_notes);
    {
        let mut cfg = state.config.write().await;
        cfg.system.last_seen_version = Some(CURRENT_VERSION.to_string());
        let _ = state.storage.save_config(&cfg);
    }

    // Verify target downloaded binary actually exists on disk before attempting swap/launch
    let clean_temp_path = clean_windows_path(&temp_path);
    if !clean_temp_path.is_file() {
        return Err(AppError::System(i18n::err_update_file_missing(
            lang,
            &clean_temp_path.to_string_lossy(),
        )));
    }

    emit_progress(ctx, "installing", 100, downloaded, total_bytes);
    push_updater_log(
        ctx,
        LogCategory::System,
        i18n::log_update_installing(
            lang,
            &info.latest_version,
            &clean_temp_path.to_string_lossy(),
        ),
    )
    .await;

    // 5. Apply update cleanly according to OS & execution mode
    let current_exe = clean_windows_path(&std::env::current_exe()?);
    let original_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();

    #[cfg(target_os = "linux")]
    {
        // Atomically stage + chmod +x + swap the binary while the HTTP response can still report errors.
        swap_binary_in_place(&clean_temp_path, &current_exe)?;

        let ctx_restart = ctx.clone();
        let exe_to_run = current_exe.clone();
        tokio::spawn(async move {
            // Allow POST /api/invoke & SSE `installing` event to flush cleanly to remote browsers.
            tokio::time::sleep(Duration::from_millis(250)).await;
            ctx_restart.state().is_quitting.store(true, Ordering::SeqCst);
            crate::web_ui::stop_web_ui_server(&ctx_restart).await;
            tokio::time::sleep(Duration::from_millis(250)).await;

            match ctx_restart {
                RuntimeContext::Headless(_) => {
                    // Replace process image in-place preserving PID (ideal for systemd / tmux / SSH).
                    use std::os::unix::process::CommandExt;
                    let err = std::process::Command::new(&exe_to_run)
                        .args(&original_args)
                        .exec();
                    tracing::error!("[Updater] exec() into updated binary failed: {err}");
                    std::process::exit(1);
                }
                RuntimeContext::Desktop(app) => {
                    if let Err(err) = std::process::Command::new(&exe_to_run)
                        .args(&original_args)
                        .spawn()
                    {
                        tracing::error!("[Updater] Failed to spawn updated Linux GUI binary: {err}");
                    }
                    app.exit(0);
                }
            }
        });
        return Ok(());
    }

    #[cfg(not(target_os = "linux"))]
    {
        match ctx {
            RuntimeContext::Desktop(app) => {
                let mut child = match info.install_mode {
                    InstallMode::Installed => {
                        launch_silent_installer_and_relaunch(&clean_temp_path, &current_exe)?
                    }
                    InstallMode::Portable => {
                        swap_binary_in_place(&clean_temp_path, &current_exe)?;
                        std::process::Command::new(&current_exe)
                            .args(&original_args)
                            .spawn()?
                    }
                };

                // Wait briefly (~300ms) to confirm the spawned child started cleanly before exiting
                tokio::time::sleep(Duration::from_millis(300)).await;
                if let Ok(Some(exit_status)) = child.try_wait() {
                    if !exit_status.success() {
                        return Err(AppError::System(i18n::err_update_spawn_failed(
                            lang,
                            exit_status.code().unwrap_or(-1),
                        )));
                    }
                }

                state.is_quitting.store(true, Ordering::SeqCst);
                crate::web_ui::stop_web_ui_server(ctx).await;
                app.exit(0);
                Ok(())
            }
            RuntimeContext::Headless(_) => {
                swap_binary_in_place(&clean_temp_path, &current_exe)?;
                let ctx_restart = ctx.clone();
                let exe_to_run = current_exe.clone();
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    ctx_restart.state().is_quitting.store(true, Ordering::SeqCst);
                    crate::web_ui::stop_web_ui_server(&ctx_restart).await;
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    if let Err(err) = std::process::Command::new(&exe_to_run)
                        .args(&original_args)
                        .spawn()
                    {
                        tracing::error!("[Updater] Failed to spawn updated headless binary: {err}");
                    }
                    std::process::exit(0);
                });
                Ok(())
            }
        }
    }
}

fn launch_silent_installer_and_relaunch(
    installer_path: &Path,
    current_exe: &Path,
) -> AppResult<std::process::Child> {
    let clean_installer = clean_windows_path(installer_path);
    let clean_exe = clean_windows_path(current_exe);
    let installer_str = clean_installer.to_string_lossy().to_string();
    let is_msi = installer_str.to_lowercase().ends_with(".msi");

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        // Write a clean temporary .cmd helper that receives sanitized paths as %1 and %2
        // (avoids Rust's `\"` quoting inside `cmd /C` strings which caused Windows Shell `\\` errors).
        let temp_dir = clean_windows_path(&std::env::temp_dir());
        let helper_bat = clean_windows_path(&temp_dir.join(format!(
            "twitchviewer-apply-update-{}.cmd",
            uuid::Uuid::new_v4()
        )));

        let install_line = if is_msi {
            r#"msiexec /i "%~1" /qn"#
        } else {
            r#""%~1" /S"#
        };
        let bat_body = format!(
            "@echo off\r\nping -n 3 127.0.0.1 >nul\r\n{install_line}\r\nif exist \"%~2\" start \"\" \"%~2\"\r\ndel /f /q \"%~1\" >nul 2>&1\r\ndel /f /q \"%~f0\" >nul 2>&1\r\n"
        );
        fs::write(&helper_bat, bat_body.as_bytes())?;

        // Using `cmd.exe /D /C call <bat> <installer> <exe>` guarantees `cmd.exe` does NOT
        // strip outer quotes when multiple paths contain spaces, and no argument contains quotes.
        let child = std::process::Command::new("cmd.exe")
            .args(["/D", "/C", "call"])
            .arg(&helper_bat)
            .arg(&clean_installer)
            .arg(&clean_exe)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;

        Ok(child)
    }

    #[cfg(not(windows))]
    {
        let _ = (clean_installer, clean_exe, is_msi);
        Err(AppError::System("Windows-only installer".to_string()))
    }
}

/// Atomically replaces `current_exe` with the verified `downloaded_path`:
/// - Stages into `<current_exe>.new` on the same filesystem (handles `/tmp` -> `/home` cross-device moves)
/// - Applies `chmod 0755` on Unix/Linux
/// - Renames `current_exe` -> `<current_exe>.old` and swaps `<current_exe>.new` -> `current_exe`
/// - Rolls back automatically on any error so the binary is never lost
fn swap_binary_in_place(downloaded_path: &Path, current_exe: &Path) -> AppResult<()> {
    let clean_downloaded = clean_windows_path(downloaded_path);
    let clean_exe = clean_windows_path(current_exe);
    let old_path = PathBuf::from(format!("{}.old", clean_exe.to_string_lossy()));
    let staged_new = PathBuf::from(format!("{}.new", clean_exe.to_string_lossy()));
    let _ = fs::remove_file(&old_path);
    let _ = fs::remove_file(&staged_new);

    // Stage the downloaded binary onto the same filesystem as `current_exe` first
    let stage_res = fs::rename(&clean_downloaded, &staged_new).or_else(|_| {
        fs::copy(&clean_downloaded, &staged_new)?;
        let _ = fs::remove_file(&clean_downloaded);
        Ok::<(), std::io::Error>(())
    });
    if let Err(err) = stage_res {
        let _ = fs::remove_file(&staged_new);
        return Err(AppError::Io(err));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(err) = fs::set_permissions(&staged_new, fs::Permissions::from_mode(0o755)) {
            let _ = fs::remove_file(&staged_new);
            return Err(AppError::Io(err));
        }
    }

    // Both Windows and Linux allow renaming a currently running executable to `.old`
    if let Err(err) = fs::rename(&clean_exe, &old_path) {
        let _ = fs::remove_file(&staged_new);
        return Err(AppError::Io(err));
    }

    if let Err(err) = fs::rename(&staged_new, &clean_exe) {
        // Roll back so the user is never left without an executable
        let _ = fs::rename(&old_path, &clean_exe);
        let _ = fs::remove_file(&staged_new);
        return Err(AppError::Io(err));
    }

    Ok(())
}

/// Parses a standard `SHA256SUMS.txt` (`<hash>  <filename>`) and returns the lowercase 64-hex hash.
pub fn parse_sha256sums_for_file(content: &str, filename: &str) -> Option<String> {
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let rest = parts.next()?.trim_start_matches('*');
        if rest.eq_ignore_ascii_case(filename)
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_lowercase());
        }
    }
    None
}

/// Extracts the English and French changelog sections from a bilingual GitHub Release body.
pub fn extract_bilingual_release_notes(raw_body: &str, tag_name: &str) -> (String, String) {
    let en = extract_section_between(raw_body, "## English", &["### Windows SmartScreen", "---", "## Français"])
        .filter(|s| !s.is_empty());
    let fr = extract_section_between(raw_body, "## Français", &["### Note Windows SmartScreen", "---", "## Checksums"])
        .filter(|s| !s.is_empty());

    let fallback = if raw_body.trim().is_empty() {
        format!("TwitchViewer {tag_name}")
    } else {
        raw_body.trim().to_string()
    };

    match (en, fr) {
        (Some(e), Some(f)) => (e, f),
        (Some(e), None) => (e.clone(), e),
        (None, Some(f)) => (f.clone(), f),
        (None, None) => (fallback.clone(), fallback),
    }
}

fn extract_section_between(text: &str, start_marker: &str, end_markers: &[&str]) -> Option<String> {
    let start_idx = text.find(start_marker)?;
    let after = &text[start_idx + start_marker.len()..];
    let after_line = after.trim_start_matches(['\r', '\n']);

    let mut end_pos = after_line.len();
    for marker in end_markers {
        if let Some(pos) = after_line.find(marker) {
            if pos < end_pos {
                end_pos = pos;
            }
        }
    }

    let slice = after_line[..end_pos].trim();
    if slice.is_empty() {
        None
    } else {
        Some(slice.to_string())
    }
}

/// Extracts a specific version section (`## [1.2.1]`) from a Keep a Changelog file.
pub fn extract_changelog_section(changelog: &str, version: &str) -> Option<String> {
    let clean = version.trim().trim_start_matches(['v', 'V']);
    let header_prefix = format!("## [{clean}]");
    let start_idx = changelog.find(&header_prefix)?;
    let rest = &changelog[start_idx..];
    let newline_idx = rest.find('\n')?;
    let body = &rest[newline_idx + 1..];

    let mut end_idx = body.len();
    for (idx, _) in body.match_indices("\n## [") {
        if idx < end_idx {
            end_idx = idx;
            break;
        }
    }
    for (idx, _) in body.match_indices("\n[Unreleased]:") {
        if idx < end_idx {
            end_idx = idx;
            break;
        }
    }

    let trimmed = body[..end_idx].trim().trim_end_matches("---").trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

fn emit_progress(
    ctx: &RuntimeContext,
    stage: &str,
    percent: u8,
    downloaded_bytes: u64,
    total_bytes: u64,
) {
    emit_if_window_open(
        ctx,
        EVENT_UPDATE_PROGRESS,
        UpdateProgressPayload {
            stage: stage.to_string(),
            percent,
            downloaded_bytes,
            total_bytes,
            error: None,
        },
    );
}

async fn push_updater_log(ctx: &RuntimeContext, category: LogCategory, message: String) {
    let state = ctx.state();
    let entry = LogEntry {
        id: uuid::Uuid::new_v4().to_string(),
        timestamp: Utc::now(),
        category,
        channel_login: None,
        message,
        giveaway_command: None,
        giveaway_auto_sent: None,
        is_debug: false,
    };
    state.push_log(entry.clone()).await;
    emit_if_window_open(ctx, EVENT_LOG_ADDED, LogAddedPayload { entry });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_semver_tags_correctly() {
        assert_eq!(
            SemVer::parse("v1.2.1"),
            Some(SemVer {
                major: 1,
                minor: 2,
                patch: 1
            })
        );
        assert_eq!(
            SemVer::parse("2.0.0"),
            Some(SemVer {
                major: 2,
                minor: 0,
                patch: 0
            })
        );
        assert!(SemVer::parse("v1.2.0").unwrap() > SemVer::parse("v1.1.0").unwrap());
        assert!(SemVer::parse("v1.10.0").unwrap() > SemVer::parse("v1.2.1").unwrap());
    }

    #[test]
    fn computes_exact_and_fallback_versions_behind() {
        let v100 = SemVer::parse("1.0.0").unwrap();
        let v120 = SemVer::parse("1.2.0").unwrap();
        // Exact list count: 1.0.1, 1.1.0, 1.2.0 -> 3 versions behind (mandatory)
        assert_eq!(compute_versions_behind(v100, v120, 3, true), 3);
        // Same version -> 0
        assert_eq!(compute_versions_behind(v120, v120, 0, true), 0);
        // Fallback when current version is older than fetched window
        assert!(compute_versions_behind(v100, SemVer::parse("2.0.0").unwrap(), 1, false) >= 3);
    }

    #[test]
    fn parses_sha256sums_lines_strictly() {
        let hash = "a".repeat(64);
        let content = format!(
            "{hash}  TwitchViewer-1.2.1-x64-portable.exe\n1234  bad.exe\n"
        );
        assert_eq!(
            parse_sha256sums_for_file(&content, "TwitchViewer-1.2.1-x64-portable.exe"),
            Some(hash)
        );
        assert_eq!(parse_sha256sums_for_file(&content, "bad.exe"), None);
        assert_eq!(parse_sha256sums_for_file(&content, "missing.exe"), None);
    }

    #[test]
    fn extracts_bilingual_notes_from_github_release_body() {
        let body = r#"[English](#english) · [Français](#français)

## English

### Added
- Giveaway Radar

### Windows SmartScreen Note
SmartScreen text

---

## Français

### Ajouts
- Radar Giveaways

### Note Windows SmartScreen
Texte SmartScreen

---

## Checksums (SHA-256) & VirusTotal
"#;
        let (en, fr) = extract_bilingual_release_notes(body, "v1.2.0");
        assert!(en.contains("Giveaway Radar"));
        assert!(!en.contains("SmartScreen"));
        assert!(fr.contains("Radar Giveaways"));
        assert!(!fr.contains("SmartScreen"));
    }

    #[test]
    fn extracts_embedded_changelog_for_current_version() {
        let en = extract_changelog_section(EMBEDDED_CHANGELOG_EN, CURRENT_VERSION);
        let fr = extract_changelog_section(EMBEDDED_CHANGELOG_FR, CURRENT_VERSION);
        assert!(en.is_some());
        assert!(fr.is_some());
    }

    #[test]
    fn detects_installed_vs_portable_paths() {
        assert_eq!(
            detect_install_mode_for_path(Path::new(
                r"C:\Users\alice\AppData\Local\Programs\TwitchViewer\TwitchViewer.exe"
            )),
            InstallMode::Installed
        );
        assert_eq!(
            detect_install_mode_for_path(Path::new(
                r"C:\Program Files\TwitchViewer\TwitchViewer.exe"
            )),
            InstallMode::Installed
        );
        assert_eq!(
            detect_install_mode_for_path(Path::new(
                r"D:\Portable\TwitchViewer-1.2.1-x64-portable.exe"
            )),
            InstallMode::Portable
        );
    }

    #[test]
    fn cleans_windows_unc_and_duplicate_backslashes() {
        assert_eq!(
            clean_windows_path(Path::new(r"\\?\C:\Users\Alice\AppData\Local\Programs\TwitchViewer\TwitchViewer.exe")),
            PathBuf::from(r"C:\Users\Alice\AppData\Local\Programs\TwitchViewer\TwitchViewer.exe")
        );
        assert_eq!(
            clean_windows_path(Path::new(r"\\?\UNC\server\share\TwitchViewer.exe")),
            PathBuf::from(r"\\server\share\TwitchViewer.exe")
        );
        assert_eq!(
            clean_windows_path(Path::new(r"C:\Users\\Alice\\Temp\\setup.exe")),
            PathBuf::from(r"C:\Users\Alice\Temp\setup.exe")
        );
    }

    #[test]
    fn picks_platform_specific_assets_and_checksums_for_linux_and_windows() {
        let assets = vec![
            GithubAsset {
                name: "TwitchViewer-1.12.0-x64-setup.exe".into(),
                browser_download_url: "https://example.test/setup.exe".into(),
                size: 100,
            },
            GithubAsset {
                name: "TwitchViewer-1.12.0-x64-portable.exe".into(),
                browser_download_url: "https://example.test/portable.exe".into(),
                size: 100,
            },
            GithubAsset {
                name: "SHA256SUMS.txt".into(),
                browser_download_url: "https://example.test/SHA256SUMS.txt".into(),
                size: 10,
            },
            GithubAsset {
                name: "TwitchViewer-1.12.0-linux-x86_64.tar.gz".into(),
                browser_download_url: "https://example.test/linux.tar.gz".into(),
                size: 90,
            },
            GithubAsset {
                name: "TwitchViewer-1.12.0-linux-x86_64".into(),
                browser_download_url: "https://example.test/linux-bin".into(),
                size: 120,
            },
            GithubAsset {
                name: "SHA256SUMS-linux.txt".into(),
                browser_download_url: "https://example.test/SHA256SUMS-linux.txt".into(),
                size: 10,
            },
        ];

        // Linux selects raw x86_64 binary (not .tar.gz) & SHA256SUMS-linux.txt
        let linux_asset = pick_target_asset_for_platform(&assets, InstallMode::Portable, true)
            .expect("linux asset");
        assert_eq!(linux_asset.name, "TwitchViewer-1.12.0-linux-x86_64");
        assert_eq!(
            pick_sha256sums_url_for_platform(&assets, true).as_deref(),
            Some("https://example.test/SHA256SUMS-linux.txt")
        );

        // Windows selects setup/portable & SHA256SUMS.txt
        let win_portable = pick_target_asset_for_platform(&assets, InstallMode::Portable, false)
            .expect("win portable");
        assert_eq!(win_portable.name, "TwitchViewer-1.12.0-x64-portable.exe");
        let win_installed = pick_target_asset_for_platform(&assets, InstallMode::Installed, false)
            .expect("win installed");
        assert_eq!(win_installed.name, "TwitchViewer-1.12.0-x64-setup.exe");
        assert_eq!(
            pick_sha256sums_url_for_platform(&assets, false).as_deref(),
            Some("https://example.test/SHA256SUMS.txt")
        );
    }
}
