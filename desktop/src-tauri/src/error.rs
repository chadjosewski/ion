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

impl HerdError {
    /// The message without the variant prefix that `Display` adds.
    pub(crate) fn detail(&self) -> String {
        match self {
            HerdError::System(m) | HerdError::Server(m) => m.clone(),
            _ => self.to_string(),
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detail_is_the_message_without_the_prefix_display_adds() {
        assert_eq!(HerdError::System("a".into()).detail(), "a");
        assert_eq!(HerdError::System("a".into()).to_string(), "system detection failed: a");
        assert_eq!(HerdError::Server("b".into()).detail(), "b");
        assert_eq!(HerdError::Server("b".into()).to_string(), "server request failed: b");
        assert_eq!(HerdError::Cancelled.detail(), "download cancelled", "a variant with no message of its own keeps its text");
    }
}
