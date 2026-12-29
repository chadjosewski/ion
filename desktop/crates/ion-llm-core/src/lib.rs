//! ion's shared core: the logic that the desktop app (`ion-llm`) and
//! `ion-llm-daemon` both use.
//!
//! This crate never depends on Tauri, directly or through another crate.
//! Windows, Tauri command wrappers and Tauri event emission stay in the
//! desktop package; CI fails if `cargo tree -p ion-llm-core -e normal` lists a
//! `tauri` package.

#[doc(hidden)]
pub mod commands;
#[doc(hidden)]
pub mod engine;
#[cfg(any(windows, target_os = "linux"))]
#[doc(hidden)]
pub mod engine_key;
#[doc(hidden)]
pub mod error;
#[doc(hidden)]
pub mod events;
#[cfg(test)]
mod golden_tests;
#[doc(hidden)]
pub mod hf_auth;
pub mod launch_policy;
#[doc(hidden)]
pub mod launcher;
#[cfg(windows)]
#[doc(hidden)]
pub mod launcher_stop;
#[doc(hidden)]
pub mod logging;
#[doc(hidden)]
pub mod model_context;
#[doc(hidden)]
pub mod net;
/// The question before a launch that lets a model or a client act on this computer.
pub mod option_guard;
#[doc(hidden)]
pub mod paths;
#[doc(hidden)]
pub mod process;
#[doc(hidden)]
pub mod state;
#[cfg(any(windows, test))]
#[doc(hidden)]
pub mod task;
#[cfg(any(target_os = "linux", target_os = "macos", test))]
#[doc(hidden)]
pub mod unix_autostart;

// The hidden reexports are for tests/lifecycle.rs: exactly the core items it drives.
#[doc(hidden)]
pub use commands::server::{get_server_state, start_server, stop_server, StartStatus};
#[doc(hidden)]
pub use error::{IonError, IonResult};
#[doc(hidden)]
pub use events::{EventSink, IonEvent};
pub use launch_policy::Extensions;
#[doc(hidden)]
pub use paths::DataRoot;
#[doc(hidden)]
pub use state::AppState;

/// ion-llm-core's package version. The app version Settings reports comes from
/// this package, so it must equal the desktop package's version.
#[doc(hidden)]
pub const PKG_VERSION: &str = env!("CARGO_PKG_VERSION");
