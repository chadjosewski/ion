//! System information commands.

use crate::commands::system::{self, HardwareInfo, PlatformInfo};
use crate::HerdResult;

#[tauri::command]
pub fn get_platform_info() -> PlatformInfo {
    system::get_platform_info()
}

#[tauri::command]
pub async fn get_hardware_info() -> HerdResult<HardwareInfo> {
    system::get_hardware_info().await
}
