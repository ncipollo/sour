use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

use crate::feature::config::FILE_NAME;
use crate::feature::repo::RepoError;

/// Why a config file could not be used.
#[derive(Debug)]
pub enum ConfigError {
    Read {
        path: PathBuf,
        source: io::Error,
    },
    /// No path was given, and the working directory has no `sour.toml`.
    NotFound,
    /// The config has nothing for the command.
    NoSection {
        path: PathBuf,
        name: &'static str,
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
            Self::NotFound => write!(
                f,
                "no {FILE_NAME} in the working directory; give the path of a config"
            ),
            Self::NoSection { path, name } => {
                write!(f, "the config {path:?} has no `{name}` section to use")
            }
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
