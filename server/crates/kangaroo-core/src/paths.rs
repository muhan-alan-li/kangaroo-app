//! The single source of truth for environment variables and workspace paths.

use std::path::{Path, PathBuf};

pub const ENV_ROOT: &str = "KANGAROO_ROOT";
pub const ENV_SOCKET_PATH: &str = "KANGAROO_SOCKET_PATH";
pub const ENV_TEST_SERVER: &str = "KANGAROO_TEST_SERVER";

pub const DATA_DIR: &str = "data";
pub const CONFIG_DIR: &str = "data/config";
pub const PROFILE_DIR: &str = "data/profile";
pub const STATE_DIR: &str = "data/state";

/// The workspace root: `KANGAROO_ROOT` when set, else the current directory.
pub fn root() -> PathBuf {
    std::env::var_os(ENV_ROOT)
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| ".".into()))
}

pub fn config_dir(root: &Path) -> PathBuf {
    root.join(CONFIG_DIR)
}

pub fn state_dir(root: &Path) -> PathBuf {
    root.join(STATE_DIR)
}
