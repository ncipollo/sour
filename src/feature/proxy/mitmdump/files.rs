use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process;

use sha2::{Digest, Sha256};

use crate::feature::data_dir;
use crate::feature::proxy::{ProxyConfig, ProxyError, Recording};

const ADDON: &str = include_str!("../../../../addon/sour_policy.py");

/// The files one proxy process reads and writes.
pub(super) struct RunFiles {
    pub config_dir: PathBuf,
    pub addon: PathBuf,
    pub policy: PathBuf,
    /// The socket where the proxy asks for the values to inject, if there are any.
    pub secrets: Option<PathBuf>,
    pub log: PathBuf,
    /// The proxy's own standard output and error.
    pub output: PathBuf,
    pub recording: Option<Recording>,
    pub policy_hash: String,
}

impl RunFiles {
    pub(super) fn prepare(config: &ProxyConfig) -> Result<Self, ProxyError> {
        private_dir(&config.data_dir)?;
        let config_dir = data_dir::proxy_config_dir(&config.data_dir);
        private_dir(&config_dir)?;
        reject_config_files(&config_dir)?;
        let run_dir = match config.status_path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(run_dir)
            .map_err(|source| io_error(run_dir, source))?;
        // mitmproxy reloads a script whose file changes, and enforces nothing while it does. Each
        // run gets its own copy, which no other run touches.
        let addon = run_dir.join("sour_policy.py");
        replace_file(&addon, ADDON.as_bytes())?;
        let policy = run_dir.join("policy.compiled.json");
        let json =
            serde_json::to_vec(&config.policy).map_err(|error| io_error(&policy, error.into()))?;
        replace_file(&policy, &json)?;

        Ok(Self {
            config_dir,
            addon,
            policy,
            secrets: config
                .injector
                .is_some()
                .then(|| run_dir.join("secrets.sock")),
            log: config.status_path.clone(),
            output: run_dir.join("mitmdump.log"),
            recording: config.recording.clone(),
            policy_hash: hex_sha256(&json),
        })
    }
}

/// Creates a directory with mode 0700, or checks that an existing one is private.
fn private_dir(path: &Path) -> Result<(), ProxyError> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|source| io_error(path, source))?;
    let metadata = fs::symlink_metadata(path).map_err(|source| io_error(path, source))?;
    if !metadata.is_dir() || metadata.permissions().mode() & 0o077 != 0 {
        return Err(ProxyError::Insecure(path.to_owned()));
    }
    Ok(())
}

// mitmproxy reads these from its configuration directory, and they can switch off interception.
fn reject_config_files(config_dir: &Path) -> Result<(), ProxyError> {
    for name in ["config.yaml", "config.yml"] {
        let path = config_dir.join(name);
        if path.symlink_metadata().is_ok() {
            return Err(ProxyError::UnexpectedConfig(path));
        }
    }
    Ok(())
}

// Written aside and renamed, so a parallel run never reads half a file.
pub(super) fn replace_file(path: &Path, contents: &[u8]) -> Result<(), ProxyError> {
    let temporary = path.with_extension(format!("{}.tmp", process::id()));
    let write = || -> io::Result<()> {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&temporary)?
            .write_all(contents)?;
        fs::rename(&temporary, path)
    };
    write().map_err(|source| io_error(path, source))
}

pub(super) fn io_error(path: &Path, source: io::Error) -> ProxyError {
    ProxyError::Io {
        path: path.to_owned(),
        source,
    }
}

pub(super) fn hex_sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
