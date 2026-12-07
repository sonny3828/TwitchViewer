use serde::Serialize;

use super::state::{LogEntry, MemoryMetrics, RadarAlert};
use crate::updater::UpdateInfo;

pub const EVENT_STATE_CHANGED: &str = "tv://state-changed";
pub const EVENT_LOG_ADDED: &str = "tv://log-added";
pub const EVENT_PAUSED_CHANGED: &str = "tv://paused-changed";
pub const EVENT_MEMORY_UPDATED: &str = "tv://memory-updated";
pub const EVENT_RADAR_UPDATED: &str = "tv://radar-updated";
pub const EVENT_RADAR_ALERT: &str = "tv://radar-alert";
pub const EVENT_UPDATE_AVAILABLE: &str = "tv://update-available";
pub const EVENT_UPDATE_PROGRESS: &str = "tv://update-progress";

#[derive(Debug, Clone, Serialize)]
pub struct PausedChangedPayload {
    pub paused: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogAddedPayload {
    pub entry: LogEntry,
}

#[derive(Debug, Clone, Serialize)]
pub struct MemoryUpdatedPayload {
    pub memory: MemoryMetrics,
}

#[derive(Debug, Clone, Serialize)]
pub struct RadarAlertPayload {
    pub alert: RadarAlert,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateAvailablePayload {
    pub info: UpdateInfo,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateProgressPayload {
    pub stage: String,
    pub percent: u8,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
}
