//! The per-install directory that holds the proxy CA and run logs.

use std::env;
use std::error::Error;
use std::fmt;
use std::fs::{self, DirBuilder, File, TryLockError};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const LEGACY: &str = "Library/Application Support/sour";

fn home() -> Option<PathBuf> {
    env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
}

/// `~/.sour`, or `None` without a home directory.
pub fn data_dir() -> Option<PathBuf> {
    home().map(|home| home.join(".sour"))
}

/// What [`migrate`] did.
#[derive(Debug, PartialEq, Eq)]
pub enum Migration {
    /// There was nothing to move, or no home directory.
    Unneeded,
    /// The old directory was renamed to the new one.
    Moved,
    /// Both directories exist; the old one is left alone and unused.
    BothExist(PathBuf),
}

/// Why the old directory could not be moved.
#[derive(Debug)]
pub enum MigrateError {
    /// A volume is in use, so a run from an older sour may still be active.
    Active(PathBuf),
    Io {
        from: PathBuf,
        to: PathBuf,
        source: io::Error,
    },
}

impl fmt::Display for MigrateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Active(lock) => write!(
                f,
                "cannot move sour's data to ~/.sour while a run is using {}; stop it and try again",
                lock.display()
            ),
            Self::Io { from, to, source } => write!(
                f,
                "cannot move {} to {}: {source}",
                from.display(),
                to.display()
            ),
        }
    }
}

impl Error for MigrateError {}

/// Moves the data directory of an older sour to `~/.sour`, keeping the CA the images trust.
/// Run it before anything reads the data directory.
pub fn migrate() -> Result<Migration, MigrateError> {
    match home() {
        Some(home) => migrate_between(&home.join(LEGACY), &home.join(".sour")),
        None => Ok(Migration::Unneeded),
    }
}

fn migrate_between(old: &Path, new: &Path) -> Result<Migration, MigrateError> {
    if !old.is_dir() {
        return Ok(Migration::Unneeded);
    }
    if new.exists() {
        return Ok(Migration::BothExist(old.to_owned()));
    }
    if let Some(lock) = held_lock(&old.join("volumes")) {
        return Err(MigrateError::Active(lock));
    }
    // A rename inside one filesystem is atomic and copies nothing, however large the volumes.
    fs::rename(old, new).map_err(|source| MigrateError::Io {
        from: old.to_owned(),
        to: new.to_owned(),
        source,
    })?;
    Ok(Migration::Moved)
}

/// A volume lock held by a running process, if any.
fn held_lock(volumes: &Path) -> Option<PathBuf> {
    let entries = fs::read_dir(volumes).ok()?;
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "lock"))
        .find(|path| {
            File::options()
                .write(true)
                .open(path)
                .is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
        })
}
/// Where the proxy keeps its CA and configuration.
pub fn proxy_config_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("mitmproxy")
}

/// The `mitmdump` that `sour setup` installs for sour's own use. Its Python has what the addon
/// imports, which the Homebrew cask's does not.
pub fn managed_mitmdump(data_dir: &Path) -> PathBuf {
    data_dir.join("mitmproxy-venv/bin/mitmdump")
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

    fn tree(root: &Path) -> (PathBuf, PathBuf) {
        let old = root.join(LEGACY);
        fs::create_dir_all(old.join("mitmproxy")).unwrap();
        fs::write(old.join("mitmproxy/mitmproxy-ca-cert.pem"), "ca").unwrap();
        (old, root.join(".sour"))
    }

    #[test]
    fn the_old_directory_moves_with_its_contents() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = tree(root.path());
        assert_eq!(migrate_between(&old, &new).unwrap(), Migration::Moved);
        assert!(!old.exists());
        assert_eq!(fs::read(ca_certificate(&new)).unwrap(), b"ca");
    }

    #[test]
    fn nothing_moves_without_an_old_directory() {
        let root = tempfile::tempdir().unwrap();
        let new = root.path().join(".sour");
        let old = root.path().join("old");
        assert_eq!(migrate_between(&old, &new).unwrap(), Migration::Unneeded);
        assert!(!new.exists());
    }

    #[test]
    fn an_existing_new_directory_is_never_replaced() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = tree(root.path());
        fs::create_dir(&new).unwrap();
        assert_eq!(
            migrate_between(&old, &new).unwrap(),
            Migration::BothExist(old.clone())
        );
        assert!(old.join("mitmproxy").is_dir());
        assert!(!new.join("mitmproxy").exists());
    }

    #[test]
    fn a_volume_in_use_blocks_the_move() {
        let root = tempfile::tempdir().unwrap();
        let (old, new) = tree(root.path());
        fs::create_dir(old.join("volumes")).unwrap();
        let held = File::create(old.join("volumes/data.lock")).unwrap();
        held.lock().unwrap();
        assert!(matches!(
            migrate_between(&old, &new),
            Err(MigrateError::Active(_))
        ));
        assert!(old.is_dir() && !new.exists());
    }

    #[test]
    fn timestamps_are_utc_and_sortable() {
        assert_eq!(timestamp(0), "19700101-000000");
        assert_eq!(timestamp(1_700_000_000), "20231114-221320");
    }
}
