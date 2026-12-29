//! Where images, VMs and volumes are kept, when the user moves them off the default, such as to an
//! external drive.
//!
//! The setting is saved in `<data dir>/config.toml`. The CA, image passwords and run logs stay in
//! the data directory.

mod error;
#[cfg(test)]
mod tests;

use std::env;
use std::ffi::OsStr;
use std::fs::{self, DirBuilder};
use std::io::ErrorKind;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use error::StorageError;

const CONFIG: &str = "config.toml";
/// Tells the chosen directory from an empty one left where a drive used to be mounted.
const MARKER: &str = ".sour-storage";
const TART_HOME: &str = "TART_HOME";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    storage: PathBuf,
}

/// A location the user chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Storage {
    root: PathBuf,
}

impl Storage {
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where `tart` keeps images and VMs.
    pub fn tart_home(&self) -> PathBuf {
        self.root.join("tart")
    }

    pub fn volumes(&self) -> PathBuf {
        self.root.join("volumes")
    }

    pub fn is_available(&self) -> bool {
        self.root.join(MARKER).is_file()
    }
}

/// The saved location, whether or not it can be reached now.
pub fn configured(data_dir: &Path) -> Result<Option<Storage>, StorageError> {
    let path = data_dir.join(CONFIG);
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(StorageError::Io { path, error }),
    };
    let config: Config = toml::from_str(&text).map_err(|error| StorageError::Config {
        path,
        reason: error.message().to_owned(),
    })?;
    Ok(Some(Storage {
        root: config.storage,
    }))
}

/// The saved location, which has to be reachable. There is no falling back to the default.
pub fn available(data_dir: &Path) -> Result<Option<Storage>, StorageError> {
    match configured(data_dir)? {
        Some(storage) if !storage.is_available() => Err(StorageError::Unavailable(storage.root)),
        storage => Ok(storage),
    }
}

pub fn volumes_dir(data_dir: &Path) -> Result<PathBuf, StorageError> {
    let storage = available(data_dir)?;
    Ok(storage.map_or_else(|| data_dir.join("volumes"), |storage| storage.volumes()))
}

/// Saves `directory` as the location, creating it if its parent exists. Nothing is moved there.
pub fn set(data_dir: &Path, directory: &Path) -> Result<Storage, StorageError> {
    let fail = |path: &Path| {
        let path = path.to_owned();
        move |error| StorageError::Io { path, error }
    };
    // Not recursive, so that a mistyped drive name is an error rather than a new directory.
    match fs::create_dir(directory) {
        Err(error) if error.kind() != ErrorKind::AlreadyExists => {
            return Err(fail(directory)(error));
        }
        _ => {}
    }
    let root = directory.canonicalize().map_err(fail(directory))?;
    let storage = Storage { root };
    let text = toml::to_string(&Config {
        storage: storage.root.clone(),
    })
    .map_err(|_| StorageError::NotUnicode(storage.root.clone()))?;
    let marker = storage.root.join(MARKER);
    fs::write(&marker, "").map_err(fail(&marker))?;
    // The proxy refuses a data directory that others can access.
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(data_dir)
        .map_err(fail(data_dir))?;
    let config = data_dir.join(CONFIG);
    fs::write(&config, text).map_err(fail(&config))?;
    Ok(storage)
}

/// Goes back to the default locations, leaving what is stored where it is.
pub fn reset(data_dir: &Path) -> Result<(), StorageError> {
    let path = data_dir.join(CONFIG);
    match fs::remove_file(&path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(StorageError::Io { path, error }),
        _ => Ok(()),
    }
}

/// Points `tart`, and everything `sour` starts, at the saved location.
///
/// # Safety
///
/// Changes the environment, so no other thread may be running yet.
pub unsafe fn activate(data_dir: Option<&Path>) -> Result<(), StorageError> {
    let Some(data_dir) = data_dir else {
        return Ok(());
    };
    let Some(storage) = available(data_dir)? else {
        return Ok(());
    };
    let home = storage.tart_home();
    fs::create_dir_all(&home).map_err(|error| StorageError::Io {
        path: home.clone(),
        error,
    })?;
    if overrides(env::var_os(TART_HOME).as_deref(), &home) {
        eprintln!(
            "sour: ignoring TART_HOME; using the saved storage location {}",
            storage.root.display()
        );
    }
    // SAFETY: the caller guarantees there is only one thread.
    unsafe { env::set_var(TART_HOME, home) };
    Ok(())
}

/// Whether the environment asks for somewhere else.
fn overrides(current: Option<&OsStr>, home: &Path) -> bool {
    current.is_some_and(|current| !current.is_empty() && Path::new(current) != home)
}
