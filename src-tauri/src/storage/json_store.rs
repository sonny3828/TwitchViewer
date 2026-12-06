use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::AppResult;
use crate::models::config::AppConfig;
use crate::models::state::{StateCache, StatsStore};

pub const CONFIG_FILE: &str = "config.json";
pub const STATE_CACHE_FILE: &str = "state_cache.json";
pub const STATS_FILE: &str = "stats.json";

#[derive(Debug, Clone)]
pub struct JsonStorage {
    base_dir: PathBuf,
}

impl JsonStorage {
    pub fn new(base_dir: PathBuf) -> AppResult<Self> {
        fs::create_dir_all(&base_dir)?;
        Ok(Self { base_dir })
    }

    pub fn base_dir(&self) -> &Path {
        &self.base_dir
    }

    pub fn load_config(&self) -> AppResult<AppConfig> {
        self.read_or_default(CONFIG_FILE)
    }

    pub fn save_config(&self, config: &AppConfig) -> AppResult<()> {
        self.write_atomic(CONFIG_FILE, config)
    }

    pub fn load_state_cache(&self) -> AppResult<StateCache> {
        self.read_or_default(STATE_CACHE_FILE)
    }

    pub fn save_state_cache(&self, cache: &StateCache) -> AppResult<()> {
        self.write_atomic(STATE_CACHE_FILE, cache)
    }

    pub fn load_stats(&self) -> AppResult<StatsStore> {
        self.read_or_default(STATS_FILE)
    }

    pub fn save_stats(&self, stats: &StatsStore) -> AppResult<()> {
        self.write_atomic(STATS_FILE, stats)
    }

    pub fn export_config_to_path(&self, path: &Path, config: &AppConfig) -> AppResult<()> {
        let bytes = serde_json::to_vec_pretty(config)?;
        write_bytes_atomic(path, &bytes)
    }

    pub fn import_config_from_path(&self, path: &Path) -> AppResult<AppConfig> {
        let raw = fs::read_to_string(path)?;
        let config: AppConfig = serde_json::from_str(&raw)?;
        Ok(config)
    }

    fn read_or_default<T: DeserializeOwned + Default>(&self, filename: &str) -> AppResult<T> {
        let path = self.base_dir.join(filename);
        if !path.exists() {
            return Ok(T::default());
        }
        let raw = fs::read_to_string(&path)?;
        match serde_json::from_str::<T>(&raw) {
            Ok(parsed) => Ok(parsed),
            Err(err) => {
                // Keep a backup of corrupted file before resetting to defaults
                let backup = self.base_dir.join(format!("{filename}.corrupt.bak"));
                let _ = fs::copy(&path, backup);
                tracing::warn!(
                    "Failed to parse {}: {}. Backed up and using defaults.",
                    filename,
                    err
                );
                Ok(T::default())
            }
        }
    }

    fn write_atomic<T: Serialize>(&self, filename: &str, value: &T) -> AppResult<()> {
        let path = self.base_dir.join(filename);
        let bytes = serde_json::to_vec_pretty(value)?;
        write_bytes_atomic(&path, &bytes)
    }
}

fn write_bytes_atomic(path: &Path, bytes: &[u8]) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("data"),
        uuid::Uuid::new_v4()
    );
    let tmp_path = path.with_file_name(tmp_name);
    fs::write(&tmp_path, bytes)?;
    fs::rename(&tmp_path, path)?;
    Ok(())
}
