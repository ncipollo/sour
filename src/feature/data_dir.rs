//! The per-install directory that holds the proxy CA and run logs.

use std::env;
use std::fs::DirBuilder;
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// The public CA certificate. The private key lives beside it and never leaves the host.
pub fn ca_certificate(data_dir: &Path) -> PathBuf {
    proxy_config_dir(data_dir).join("mitmproxy-ca-cert.pem")
}

/// Creates `runs/<UTC time>-<id>`, readable only by the user.
pub fn new_log_dir(data_dir: &Path, id: &str) -> io::Result<PathBuf> {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let log_dir = data_dir
        .join("runs")
        .join(format!("{}-{id}", timestamp(seconds)));
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&log_dir)?;
    Ok(log_dir)
}

/// `YYYYMMDD-HHMMSS` in UTC.
fn timestamp(seconds: u64) -> String {
    let time = libc::time_t::try_from(seconds).unwrap_or_default();
    // SAFETY: `tm` is plain data, for which all zeroes is a valid value.
    let mut parts: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the duration of the call.
    unsafe { libc::gmtime_r(&time, &mut parts) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        parts.tm_year + 1900,
        parts.tm_mon + 1,
        parts.tm_mday,
        parts.tm_hour,
        parts.tm_min,
        parts.tm_sec
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_utc_and_sortable() {
        assert_eq!(timestamp(0), "19700101-000000");
        assert_eq!(timestamp(1_700_000_000), "20231114-221320");
    }
}
