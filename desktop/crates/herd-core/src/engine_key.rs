//! Backend-only canonical credentials. No secret is exposed through IPC.
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub(crate) use unix::{ensure_key, inspect_key, read_existing_key};
#[cfg(windows)]
pub(crate) use windows::{ensure_key, inspect_key, read_existing_key};
/// Used by the launcher's stop event, and by tests elsewhere that need a file
/// with an explicit, owner-only descriptor.
#[cfg(windows)]
pub(crate) use windows::{CurrentUser, Descriptor};
