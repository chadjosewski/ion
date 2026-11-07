//! Backend-only canonical credentials. No secret is exposed through IPC.
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub(crate) use unix::{ensure_key, inspect_key, read_existing_key};
#[cfg(windows)]
pub(crate) use windows::{ensure_key, inspect_key, read_existing_key};

pub(crate) fn has_key_argument(args: &[String]) -> bool {
    crate::net::has_key_argument(args)
}
