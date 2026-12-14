//! Launch policy commands.

use tauri::State;

use crate::commands::policy::{self, ControlGroup, LaunchPolicyFeatures, PolicyStopStatus};
use crate::launch_policy::ControlScope;
use crate::{AppState, IonResult};

#[tauri::command]
pub async fn get_policy_stop(state: State<'_, AppState>) -> IonResult<Option<PolicyStopStatus>> {
    policy::get_policy_stop(state.inner().clone()).await
}

#[tauri::command]
pub async fn acknowledge_policy_stop(state: State<'_, AppState>) -> IonResult<()> {
    policy::acknowledge_policy_stop(state.inner().clone()).await
}

#[tauri::command]
pub fn get_launch_policy_features(state: State<'_, AppState>) -> LaunchPolicyFeatures {
    policy::get_launch_policy_features(state.inner().clone())
}

#[tauri::command]
pub async fn list_controls(
    state: State<'_, AppState>,
    scope: ControlScope,
) -> IonResult<Vec<ControlGroup>> {
    policy::list_controls(state.inner().clone(), scope).await
}
