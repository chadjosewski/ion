//! The policy stop that the auto-start launcher recorded, for Settings.

use crate::launch_policy::stop_record::{clear_at, read_at, record_path};
use crate::launch_policy::PolicyStop;
use crate::{HerdError, HerdResult};

/// The launch that the auto-start launcher refuses because it was stopped
/// by policy; None when there is none.
#[tauri::command]
pub async fn get_policy_stop() -> HerdResult<Option<PolicyStop>> {
    tokio::task::spawn_blocking(|| read_at(&record_path()?).map_err(HerdError::System))
        .await
        .map_err(|_| HerdError::System("reading the policy stop record stopped".into()))?
}

/// Acknowledges the policy stop, so the auto-start launcher starts that
/// launch again. It succeeds when there is no stop to acknowledge.
#[tauri::command]
pub async fn acknowledge_policy_stop() -> HerdResult<()> {
    tokio::task::spawn_blocking(|| clear_at(&record_path()?).map(|_| ()))
        .await
        .map_err(|_| HerdError::System("removing the policy stop record stopped".into()))?
}
