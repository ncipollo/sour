//! The per-install directory that holds the proxy CA and run logs.

use std::env;
use std::path::{Path, PathBuf};

/// `~/Library/Application Support/sour`, or `None` without a home directory.
pub fn data_dir() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join("Library/Application Support/sour"))
}

/// Where the proxy keeps its CA and configuration.
pub fn proxy_config_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("mitmproxy")
}
