//! Engine capability and device commands.

use std::collections::BTreeMap;

use tauri::State;

use crate::engine::advanced::{self, AdvancedDetail};
use crate::engine::devices::{self, EngineDevices};
use crate::{AppState, HerdResult};

#[tauri::command]
pub(crate) async fn get_advanced_capabilities(
    state: State<'_, AppState>,
) -> HerdResult<BTreeMap<&'static str, Vec<String>>> {
    advanced::get_advanced_capabilities(state.inner().clone()).await
}

#[tauri::command]
pub(crate) async fn get_advanced_details(
    state: State<'_, AppState>,
) -> HerdResult<BTreeMap<&'static str, AdvancedDetail>> {
    advanced::get_advanced_details(state.inner().clone()).await
}

#[tauri::command]
pub(crate) async fn get_engine_devices(state: State<'_, AppState>) -> HerdResult<EngineDevices> {
    devices::get_engine_devices(state.inner().clone()).await
}
