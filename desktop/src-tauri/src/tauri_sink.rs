//! The desktop's `EventSink`: Tauri's event system, to every window.

use std::sync::Arc;

use tauri::{AppHandle, Emitter};

use crate::events::{EventSink, HerdEvent};

/// Sends each event to every window under its name.
pub struct TauriSink(pub AppHandle);

impl EventSink for TauriSink {
    fn emit(&self, event: HerdEvent) {
        let _ = self.0.emit(event.name(), &event);
    }
}

/// `app`'s sink, shared.
pub(crate) fn sink(app: &AppHandle) -> Arc<dyn EventSink> {
    Arc::new(TauriSink(app.clone()))
}
