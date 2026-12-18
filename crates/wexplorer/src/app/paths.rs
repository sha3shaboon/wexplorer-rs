//! Where wexplorer keeps its files.

use std::path::PathBuf;

fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}

/// `%APPDATA%\wexplorer` (roams with the user profile).
pub fn config_dir() -> PathBuf {
    env_dir("APPDATA").join("wexplorer")
}

pub fn default_config_file() -> PathBuf {
    config_dir().join("config.toml")
}

/// `%ProgramData%\wexplorer\config.toml`: the starting config for users who
/// have none yet (an image or an administrator puts it there).
pub fn machine_config_file() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
        .join("wexplorer")
        .join("config.toml")
}

/// `%LOCALAPPDATA%\wexplorer` (machine-local state and logs).
pub fn state_dir() -> PathBuf {
    env_dir("LOCALAPPDATA").join("wexplorer")
}

pub fn log_file() -> PathBuf {
    state_dir().join("wexplorer.log")
}

pub fn history_file() -> PathBuf {
    state_dir().join("run-history.txt")
}

pub fn user_profile() -> PathBuf {
    env_dir("USERPROFILE")
}
