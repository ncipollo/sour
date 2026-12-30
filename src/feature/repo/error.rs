use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

use crate::feature::command::CommandError;

/// Why a configuration repository could not be used. `repo` never holds a password.
#[derive(Debug)]
pub enum RepoError {
    Reference(String),
    /// `git` could not be run.
    Command(CommandError),
    Git {
        repo: String,
        reason: String,
    },
    NotCached(String),
    UnknownRevision {
        repo: String,
        revision: String,
    },
    Cache(io::Error),
    Manifest {
        repo: String,
        reason: String,
    },
    NoEntry {
        repo: String,
        key: &'static str,
    },
    File {
        repo: String,
        path: PathBuf,
        error: io::Error,
    },
    Outside {
        repo: String,
        path: PathBuf,
    },
}

impl fmt::Display for RepoError {
    // Text from files is debug-formatted so that the message stays on one line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Reference(text) => write!(
                f,
                "invalid repository {text:?}; use owner/repo or an https, ssh or file URL, \
                 optionally with #ref"
            ),
            Self::Command(error) => error.fmt(f),
            Self::Git { repo, reason } => write!(f, "cannot fetch {repo}: {reason}"),
            Self::NotCached(repo) => write!(
                f,
                "there is no cached copy of {repo}; run once without --offline"
            ),
            Self::UnknownRevision { repo, revision } => {
                write!(f, "{repo} has no tag, branch or commit {revision:?}")
            }
            Self::Cache(error) => write!(f, "cannot use the repository cache: {error}"),
            Self::Manifest { repo, reason } => write!(f, "invalid sour.toml in {repo}: {reason}"),
            Self::NoEntry { repo, key } => write!(f, "sour.toml in {repo} names no `{key}` file"),
            Self::File { repo, path, error } => {
                write!(f, "cannot read {path:?} in {repo}: {error}")
            }
            Self::Outside { repo, path } => {
                write!(f, "{path:?} in {repo} leads outside the repository")
            }
        }
    }
}

impl Error for RepoError {}
