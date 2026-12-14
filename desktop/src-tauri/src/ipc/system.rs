//! System information commands.

use crate::commands::system::{self, HardwareInfo, PlatformInfo};
use crate::IonResult;

#[tauri::command]
pub fn get_platform_info() -> PlatformInfo {
    system::get_platform_info()
}

#[tauri::command]
pub async fn get_hardware_info() -> IonResult<HardwareInfo> {
    system::get_hardware_info().await
}
