use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

#[derive(Debug)]
pub enum StorageError {
    NoHome,
    /// The saved location is not there, such as a drive that is unplugged.
    Unavailable(PathBuf),
    Config {
        path: PathBuf,
        reason: String,
    },
    NotUnicode(PathBuf),
    Io {
        path: PathBuf,
        error: io::Error,
    },
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHome => write!(f, "no home directory; set HOME"),
            Self::Unavailable(path) => write!(
                f,
                "the storage location {} is not available; connect its drive, or run `sour storage \
                 reset` to use the default",
                path.display()
            ),
            Self::Config { path, reason } => {
                write!(f, "cannot read {}: {reason}", path.display())
            }
            Self::NotUnicode(path) => {
                write!(f, "cannot save {}: it is not valid UTF-8", path.display())
            }
            Self::Io { path, error } => write!(f, "cannot use {}: {error}", path.display()),
        }
    }
}

impl Error for StorageError {}
