//! The Doctor checks command.

use tauri::State;

use crate::commands::doctor::{self, DoctorReport};
use crate::{AppState, IonResult};

#[tauri::command]
pub async fn run_doctor_checks(state: State<'_, AppState>) -> IonResult<DoctorReport> {
    doctor::run_doctor_checks(state.inner().clone()).await
}
