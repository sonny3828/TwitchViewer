use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error("Storage I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("HTTP request error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Credential manager error: {0}")]
    Keyring(String),

    #[error("Windows notification error: {0}")]
    Notification(String),

    #[error("Authentication error: {0}")]
    Auth(String),

    #[error("Twitch API error: {0}")]
    Twitch(String),

    #[error("WebSocket error: {0}")]
    WebSocket(String),

    #[error("System error: {0}")]
    System(String),

    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
