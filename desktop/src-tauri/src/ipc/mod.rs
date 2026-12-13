//! The desktop's Tauri commands and window adapters. Each command wrapper
//! keeps its command's name and argument names, takes Tauri's managed
//! `AppState` and `AppHandle`, and calls the Tauri-free function of the same
//! name with a clone of the state handle and, where it sends events, a
//! `TauriSink`.

pub(crate) mod chat_key;
pub(crate) mod doctor;
pub(crate) mod engine;
pub(crate) mod models;
pub(crate) mod open_url;
pub(crate) mod policy;
pub(crate) mod presets;
pub(crate) mod server;
pub(crate) mod server_log;
pub(crate) mod settings;
pub(crate) mod system;
