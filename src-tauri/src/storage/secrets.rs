use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

#[cfg(windows)]
const KEYRING_SERVICE: &str = "TwitchViewer";
#[cfg(windows)]
const KEYRING_ACCOUNT: &str = "twitch_oauth_session";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredSession {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub client_id: String,
    pub user_id: String,
    pub login: String,
    pub scopes: Vec<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub source: String,
}

#[cfg(windows)]
pub fn save_session(session: &StoredSession) -> AppResult<()> {
    use keyring::Entry;
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .map_err(|e| AppError::Keyring(e.to_string()))?;
    let payload = serde_json::to_string(session)?;
    entry
        .set_password(&payload)
        .map_err(|e| AppError::Keyring(e.to_string()))?;
    Ok(())
}

#[cfg(windows)]
pub fn load_session() -> AppResult<Option<StoredSession>> {
    use keyring::Entry;
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .map_err(|e| AppError::Keyring(e.to_string()))?;
    match entry.get_password() {
        Ok(raw) => {
            let session: StoredSession = serde_json::from_str(&raw)?;
            Ok(Some(session))
        }
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(AppError::Keyring(err.to_string())),
    }
}

#[cfg(windows)]
pub fn clear_session() -> AppResult<()> {
    use keyring::Entry;
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_ACCOUNT)
        .map_err(|e| AppError::Keyring(e.to_string()))?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(err) => Err(AppError::Keyring(err.to_string())),
    }
}

#[cfg(not(windows))]
fn unix_session_path() -> AppResult<std::path::PathBuf> {
    let base = std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share"))
        })
        .ok_or_else(|| {
            AppError::Keyring("Unable to resolve HOME or XDG_DATA_HOME for session storage".into())
        })?;
    let dir = base.join("com.twitchviewer.app");
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join("session.json"))
}

#[cfg(not(windows))]
pub fn save_session(session: &StoredSession) -> AppResult<()> {
    use std::io::Write;
    let path = unix_session_path()?;
    let payload = serde_json::to_string_pretty(session)?;
    let mut file = std::fs::File::create(&path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
    file.write_all(payload.as_bytes())?;
    Ok(())
}

#[cfg(not(windows))]
pub fn load_session() -> AppResult<Option<StoredSession>> {
    let path = unix_session_path()?;
    if !path.exists() {
        return Ok(None);
    }
    let raw = std::fs::read_to_string(&path)?;
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let session: StoredSession = serde_json::from_str(&raw)?;
    Ok(Some(session))
}

#[cfg(not(windows))]
pub fn clear_session() -> AppResult<()> {
    let path = unix_session_path()?;
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    Ok(())
}
