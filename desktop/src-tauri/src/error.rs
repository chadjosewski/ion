use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum HerdError {
    #[error("system detection failed: {0}")]
    System(String),

    #[error("server request failed: {0}")]
    Server(String),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("tauri error: {0}")]
    Tauri(#[from] tauri::Error),

    #[error("download cancelled")]
    Cancelled,
}

pub type HerdResult<T> = Result<T, HerdError>;

impl Serialize for HerdError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}
