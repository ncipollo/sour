use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

use crate::feature::repo::RepoError;

/// Why a config file could not be used.
#[derive(Debug)]
pub enum ConfigError {
    Read {
        path: PathBuf,
        source: io::Error,
    },
    /// A repository needs somewhere to be cached.
    NoHome,
    Repo(RepoError),
    /// What is wrong with the file, in one line.
    Invalid(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "cannot read config {path:?}: {source}"),
            Self::NoHome => write!(f, "no home directory; set HOME"),
            Self::Repo(error) => error.fmt(f),
            Self::Invalid(reason) => write!(f, "invalid config: {reason}"),
        }
    }
}

impl Error for ConfigError {}

impl From<RepoError> for ConfigError {
    fn from(error: RepoError) -> Self {
        Self::Repo(error)
    }
}
