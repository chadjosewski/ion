//! Where Herd keeps its configuration and machine-local data. Only this
//! module reads Herd's config and local-data known folders; every caller goes
//! through a `DataRoot` it was given. Home-directory defaults (the MLX
//! environment, `~/models`, LaunchAgents) and OS service paths are
//! deliberately outside this seam.

use std::path::PathBuf;

use crate::{HerdError, HerdResult};

/// The folders Herd's storage resolves against. There is no default:
/// production chooses `KnownFolders` explicitly, and tests choose `Fixed`.
#[derive(Clone, Debug)]
pub enum DataRoot {
    /// The platform's known folders, looked up on every use.
    KnownFolders,
    /// Fixed folders, as a test's temporary root. Only tests build one yet.
    #[cfg_attr(not(test), expect(dead_code))]
    Fixed {
        config: PathBuf,
        local_data: PathBuf,
    },
}

const _: () = {
    fn assert_bounds<T: Clone + Send + Sync + 'static>() {}
    let _ = assert_bounds::<DataRoot>;
};

impl DataRoot {
    /// The original platform-specific config directory, resolved but never
    /// created.
    pub fn config_dir(&self) -> HerdResult<PathBuf> {
        match self {
            Self::KnownFolders => known_config_dir(),
            Self::Fixed { config, .. } => Ok(config.clone()),
        }
    }

    /// Machine-local engine assets and credentials, separate from the fixed
    /// legacy bootstrap and the user's chosen settings and preset paths.
    pub fn local_data_dir(&self) -> HerdResult<PathBuf> {
        match self {
            Self::KnownFolders => known_local_data_dir(),
            Self::Fixed { local_data, .. } => Ok(local_data.clone()),
        }
    }
}

/// Panics with a fixed message when `HERD_DENY_KNOWN_FOLDERS=1`, so a test
/// child can prove a path never reaches a known-folder lookup. Production
/// never sets the variable.
pub(crate) fn deny_known_folders() {
    if std::env::var_os("HERD_DENY_KNOWN_FOLDERS").is_some_and(|v| v == "1") {
        panic!("herd: known-folder lookup denied (HERD_DENY_KNOWN_FOLDERS=1)");
    }
}

fn known_config_dir() -> HerdResult<PathBuf> {
    deny_known_folders();
    dirs::config_dir()
        .map(|p| p.join("com.herd.app"))
        .ok_or_else(|| HerdError::internal("The configuration directory is unavailable. Check your user profile and reopen Herd.".into()))
}

fn known_local_data_dir() -> HerdResult<PathBuf> {
    deny_known_folders();
    #[cfg(windows)]
    let base = dirs::config_local_dir();
    #[cfg(not(windows))]
    let base = dirs::data_local_dir();
    base
        .map(|p| p.join("com.herd.app"))
        .ok_or_else(|| HerdError::internal("The local application data directory is unavailable. Check your user profile and reopen Herd.".into()))
}
