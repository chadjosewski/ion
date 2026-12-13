//! Opening a Hugging Face page or a loopback address in the system browser.

use crate::commands::open_url;
use crate::HerdResult;

#[tauri::command]
pub async fn open_external_url(url: String) -> HerdResult<()> {
    open_url::open_external_url(url).await
}
