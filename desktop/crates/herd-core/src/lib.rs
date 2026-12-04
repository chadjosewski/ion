//! Herd's shared core: the logic that the desktop app (`herd`) and
//! `herd-daemon` both use.
//!
//! This crate never depends on Tauri, directly or through another crate.
//! Windows, Tauri command wrappers and Tauri event emission stay in the
//! desktop package; CI fails if `cargo tree -p herd-core -e normal` lists a
//! `tauri` package.
