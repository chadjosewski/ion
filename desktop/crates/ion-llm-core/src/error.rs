use serde::Serialize;
use thiserror::Error;

pub(crate) fn is_file_in_use(source: &std::io::Error) -> bool {
    if source.kind() == std::io::ErrorKind::ResourceBusy {
        return true;
    }
    #[cfg(windows)]
    {
        matches!(source.raw_os_error(), Some(32 | 33))
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ErrorCode {
    #[serde(rename = "validation.failed")]
    Validation,
    #[serde(rename = "not_found")]
    NotFound,
    #[serde(rename = "conflict")]
    Conflict,
    #[serde(rename = "dependency.missing")]
    Dependency,
    #[serde(rename = "upstream.unavailable")]
    Upstream,
    #[serde(rename = "internal")]
    Internal,
}

/// A conflict the UI acts on by its kind rather than its message. It travels
/// as `details.kind`; any facts about it are sibling keys of `details`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    /// Earlier model or path work still holds the path locks.
    PathsBusy,
    /// What a confirmed operation would do differs from what the user
    /// reviewed; `changed` lists the parts (`ReviewChange`).
    ReviewChanged,
    /// A Settings save changed a field that changed on disk since its copy
    /// was read; nothing was written.
    SettingsConflict,
}

/// A part of a delete review that changed since the user saw it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewChange {
    /// The files the delete removes, offers or keeps.
    Files,
    /// What uses the model: presets, Settings, auto-start or a server.
    Usage,
}

#[derive(Clone, Debug, Serialize)]
pub struct Failure {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Map<String, serde_json::Value>>,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

#[derive(Clone, Debug, Error)]
pub enum IonError {
    #[error("{0}")]
    Failure(Failure),

    #[error("download cancelled")]
    Cancelled,
}

impl IonError {
    fn classified(code: ErrorCode, message: String, retryable: bool) -> Self {
        Self::Failure(Failure {
            code,
            message,
            retryable,
            details: None,
        })
    }

    pub fn validation(message: String) -> Self {
        Self::classified(ErrorCode::Validation, message, false)
    }
    pub fn not_found(message: String) -> Self {
        Self::classified(ErrorCode::NotFound, message, false)
    }
    pub fn conflict(message: String) -> Self {
        Self::classified(ErrorCode::Conflict, message, true)
    }
    pub fn dependency(message: String) -> Self {
        Self::classified(ErrorCode::Dependency, message, false)
    }
    pub fn upstream(message: String, retryable: bool) -> Self {
        Self::classified(ErrorCode::Upstream, message, retryable)
    }
    pub fn internal(message: String) -> Self {
        Self::classified(ErrorCode::Internal, message, false)
    }

    /// A retryable conflict of `kind`, with `facts` as further `details` keys.
    pub fn typed_conflict(
        kind: ConflictKind,
        message: String,
        facts: serde_json::Map<String, serde_json::Value>,
    ) -> Self {
        let mut details = facts;
        details.insert(
            "kind".into(),
            serde_json::to_value(kind).expect("a conflict kind serializes"),
        );
        Self::conflict(message).with_details(details)
    }

    /// Earlier model or path work still holds the path locks: nothing was
    /// changed, and the same request can be sent again.
    pub fn paths_busy() -> Self {
        Self::typed_conflict(
            ConflictKind::PathsBusy,
            "ion is still finishing an earlier model or path change, so nothing was changed. Try again in a moment; if this keeps happening, restart ion.".into(),
            serde_json::Map::new(),
        )
    }

    /// The delete the user confirmed is not the one they reviewed: `changed`
    /// says which parts differ. Nothing was changed; the review is shown again.
    pub fn review_changed(changed: &[ReviewChange]) -> Self {
        let facts = serde_json::Map::from_iter([(
            "changed".into(),
            serde_json::to_value(changed).expect("review changes serialize"),
        )]);
        Self::typed_conflict(
            ConflictKind::ReviewChanged,
            "What deleting this model removes or breaks changed since you reviewed it, so nothing was deleted. Review the delete again.".into(),
            facts,
        )
    }

    /// The kind of a typed conflict, if this is one.
    pub fn conflict_kind(&self) -> Option<ConflictKind> {
        let Self::Failure(failure) = self else {
            return None;
        };
        let kind = failure.details.as_ref()?.get("kind")?;
        serde_json::from_value(kind.clone()).ok()
    }

    pub fn io(path: &std::path::Path, source: std::io::Error) -> Self {
        let message = format!("Cannot access {}: {source}. Check the path, permissions and available disk space, then try again.", path.display());
        let busy = is_file_in_use(&source);
        let error = if busy {
            Self::conflict(message)
        } else {
            Self::internal(message)
        };
        error.with_details(serde_json::Map::from_iter([(
            "path".into(),
            serde_json::Value::String(path.to_string_lossy().into_owned()),
        )]))
    }

    pub fn with_details(mut self, details: serde_json::Map<String, serde_json::Value>) -> Self {
        if let Self::Failure(failure) = &mut self {
            failure.details = Some(details);
        }
        self
    }
    /// The same failure, with `lead` before its message.
    pub(crate) fn led_by(mut self, lead: &str) -> Self {
        if let Self::Failure(failure) = &mut self {
            failure.message = format!("{lead} {}", failure.message);
        }
        self
    }
    /// The same prefix-free message used by IPC and download events.
    pub(crate) fn detail(&self) -> String {
        self.to_string()
    }
}

pub type IonResult<T> = Result<T, IonError>;

impl Serialize for IonError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        #[derive(Serialize)]
        struct Envelope<'a> {
            error: &'a Failure,
        }
        match self {
            Self::Failure(failure) => Envelope { error: failure }.serialize(serializer),
            Self::Cancelled => Err(serde::ser::Error::custom(
                "download cancellation must return a successful cancellation outcome",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_envelope_for_every_code() {
        for (error, code, retryable) in [
            (
                IonError::validation("Correct the input.".into()),
                "validation.failed",
                false,
            ),
            (
                IonError::not_found("Select an existing model.".into()),
                "not_found",
                false,
            ),
            (
                IonError::conflict("Stop the server, then retry.".into()),
                "conflict",
                true,
            ),
            (
                IonError::dependency("Install the engine.".into()),
                "dependency.missing",
                false,
            ),
            (
                IonError::upstream("Retry when the service is available.".into(), true),
                "upstream.unavailable",
                true,
            ),
            (
                IonError::internal("Restart ion, then retry.".into()),
                "internal",
                false,
            ),
        ] {
            let message = error.detail();
            assert_eq!(error.to_string(), message);
            assert_eq!(
                serde_json::to_value(error).unwrap(),
                serde_json::json!({"error": {
                    "code": code, "message": message, "retryable": retryable
                }})
            );
        }
    }

    #[test]
    fn io_names_affected_path_and_details_are_optional_objects() {
        let path = std::path::Path::new("config").join("settings.json");
        let error = IonError::io(
            &path,
            std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        );
        assert!(error.detail().contains(&path.display().to_string()));
        let value = serde_json::to_value(error).unwrap();
        assert_eq!(value["error"]["code"], "internal");
        assert_eq!(value["error"]["retryable"], false);
        assert_eq!(
            value["error"]["details"],
            serde_json::json!({"path": path.to_string_lossy()})
        );
        assert!(value["error"].get("request_id").is_none());
    }

    #[test]
    fn a_busy_path_change_is_a_retryable_conflict_of_kind_paths_busy() {
        let busy = IonError::paths_busy();
        assert_eq!(busy.conflict_kind(), Some(ConflictKind::PathsBusy));
        let value = serde_json::to_value(&busy).unwrap();
        assert_eq!(value["error"]["code"], "conflict");
        assert_eq!(value["error"]["retryable"], true);
        assert_eq!(
            value["error"]["details"],
            serde_json::json!({"kind": "paths_busy"})
        );
        let facts = serde_json::Map::from_iter([("changed".into(), serde_json::json!(["usage"]))]);
        let typed = IonError::typed_conflict(ConflictKind::PathsBusy, "x".into(), facts);
        assert_eq!(
            serde_json::to_value(&typed).unwrap()["error"]["details"],
            serde_json::json!({"kind": "paths_busy", "changed": ["usage"]})
        );
        assert_eq!(IonError::conflict("x".into()).conflict_kind(), None);
        assert_eq!(IonError::Cancelled.conflict_kind(), None);
    }

    #[test]
    fn a_changed_delete_review_is_a_retryable_conflict_naming_what_changed() {
        let changed = IonError::review_changed(&[ReviewChange::Usage]);
        assert_eq!(changed.conflict_kind(), Some(ConflictKind::ReviewChanged));
        let value = serde_json::to_value(&changed).unwrap();
        assert_eq!(value["error"]["code"], "conflict");
        assert_eq!(value["error"]["retryable"], true);
        assert!(value["error"]["message"]
            .as_str()
            .is_some_and(|m| !m.is_empty()));
        assert_eq!(
            value["error"]["details"],
            serde_json::json!({"kind": "review_changed", "changed": ["usage"]})
        );
        let both = IonError::review_changed(&[ReviewChange::Files, ReviewChange::Usage]);
        assert_eq!(
            serde_json::to_value(&both).unwrap()["error"]["details"],
            serde_json::json!({"kind": "review_changed", "changed": ["files", "usage"]})
        );
    }

    #[test]
    fn cancellation_cannot_be_serialized_as_a_command_failure() {
        assert!(serde_json::to_value(IonError::Cancelled).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn windows_file_sharing_errors_are_retryable_conflicts() {
        for code in [32, 33] {
            let value = serde_json::to_value(IonError::io(
                std::path::Path::new("model.gguf"),
                std::io::Error::from_raw_os_error(code),
            ))
            .unwrap();
            assert_eq!(value["error"]["code"], "conflict");
            assert_eq!(value["error"]["retryable"], true);
        }
    }

    #[test]
    fn serializes_prefix_free_internal_error() {
        let error =
            IonError::internal("Settings could not be read. Check the file and try again.".into());
        assert_eq!(
            serde_json::to_value(error).unwrap(),
            serde_json::json!({"error": {
                "code": "internal", "message": "Settings could not be read. Check the file and try again.",
                "retryable": false
            }})
        );
    }

    #[test]
    fn detail_and_display_are_the_same_message() {
        assert_eq!(IonError::internal("a".into()).detail(), "a");
        assert_eq!(IonError::internal("a".into()).to_string(), "a");
        assert_eq!(IonError::upstream("b".into(), false).detail(), "b");
        assert_eq!(IonError::upstream("b".into(), false).to_string(), "b");
        assert_eq!(
            IonError::Cancelled.detail(),
            "download cancelled",
            "a variant with no message of its own keeps its text"
        );
    }
}
