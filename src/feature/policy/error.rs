mod env;
mod inject;
mod rule;

use std::error::Error;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use crate::feature::repo::RepoError;

pub use env::EnvError;
pub use inject::InjectError;
pub use rule::RuleError;

/// Why a policy file or a destination could not be used.
#[derive(Debug)]
pub enum PolicyError {
    Read {
        path: PathBuf,
        source: io::Error,
    },
    Syntax {
        line: usize,
        message: String,
    },
    MissingVersion,
    /// The policy written inside another file is wrong.
    Inline(String),
    UnsupportedVersion(String),
    InvalidTarget(String),
    NestedInclude,
    UnresolvedInclude,
    NestedExtends,
    UnresolvedExtends,
    /// A repository's policy injects secrets and the local one has not agreed to that.
    SecretsNotAllowed(String),
    Repo(RepoError),
    /// A repository needs somewhere to be cached.
    NoHome,
    /// An error in one file of a split policy.
    InFile {
        path: PathBuf,
        source: Box<PolicyError>,
    },
    Rule(RuleError),
    Inject(InjectError),
    Env(EnvError),
}

impl fmt::Display for PolicyError {
    // User-supplied text is debug-formatted so that the message stays on one line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "cannot read policy {path:?}: {source}"),
            Self::Syntax { line, message } => write!(f, "invalid policy, line {line}: {message}"),
            Self::MissingVersion => write!(f, "policy is missing `version`"),
            Self::Inline(message) => write!(f, "invalid policy: {message}"),
            Self::UnsupportedVersion(found) => {
                write!(f, "unsupported policy version {found}; this build reads 1")
            }
            Self::InvalidTarget(target) => {
                write!(f, "invalid destination {target:?}; use host or host:port")
            }
            Self::NestedInclude => write!(f, "an included policy cannot include others"),
            Self::InFile { path, source } => write!(f, "in policy file {path:?}: {source}"),
            Self::Rule(error) => error.fmt(f),
            Self::Inject(error) => error.fmt(f),
            Self::Env(error) => error.fmt(f),
            other => other.describe_shared(f),
        }
    }
}

impl PolicyError {
    /// The message for a problem with including or extending.
    fn describe_shared(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnresolvedInclude => write!(f, "the included policy files were not loaded"),
            Self::NestedExtends => write!(
                f,
                "only the policy file given to sour can use `extends` or `extends_secrets`"
            ),
            Self::UnresolvedExtends => write!(f, "the policy it extends was not loaded"),
            Self::SecretsNotAllowed(repo) => write!(
                f,
                "the policy in {repo} has [[inject]] rules, which send secrets from this Mac; \
                 to allow that, set `extends_secrets = true`"
            ),
            Self::Repo(error) => write!(f, "{error}"),
            Self::NoHome => write!(f, "no home directory; set HOME"),
            // The others, which `fmt` handles.
            other => write!(f, "{other:?}"),
        }
    }

    pub(super) fn in_file(path: &Path, source: Self) -> Self {
        Self::InFile {
            path: path.to_owned(),
            source: Box::new(source),
        }
    }
}

impl From<RepoError> for PolicyError {
    fn from(error: RepoError) -> Self {
        Self::Repo(error)
    }
}

impl From<RuleError> for PolicyError {
    fn from(error: RuleError) -> Self {
        Self::Rule(error)
    }
}

impl From<InjectError> for PolicyError {
    fn from(error: InjectError) -> Self {
        Self::Inject(error)
    }
}

impl From<EnvError> for PolicyError {
    fn from(error: EnvError) -> Self {
        Self::Env(error)
    }
}

impl Error for PolicyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            Self::InFile { source, .. } => Some(source),
            _ => None,
        }
    }
}
