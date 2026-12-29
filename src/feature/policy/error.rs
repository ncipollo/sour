use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;

/// Why a policy file or a destination could not be used.
#[derive(Debug)]
pub enum PolicyError {
    Read { path: PathBuf, source: io::Error },
    Syntax { line: usize, message: String },
    MissingVersion,
    UnsupportedVersion(String),
    EmptyHost,
    InvalidHost(String),
    InvalidWildcard(String),
    NoPorts(String),
    InvalidPort { host: String, port: i64 },
    InvalidTarget(String),
    InjectWildcard(String),
    InjectNotAllowed(String),
    InvalidHeader(String),
    ReservedHeader(String),
    DuplicateInjection { host: String, header: String },
    InvalidEnvName(String),
    ReservedEnvName(String),
    InvalidEnvValue(String),
    EnvReference(String),
}

impl fmt::Display for PolicyError {
    // User-supplied text is debug-formatted so that the message stays on one line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "cannot read policy {path:?}: {source}"),
            Self::Syntax { line, message } => write!(f, "invalid policy, line {line}: {message}"),
            Self::MissingVersion => write!(f, "policy is missing `version`"),
            Self::UnsupportedVersion(found) => {
                write!(f, "unsupported policy version {found}; this build reads 1")
            }
            Self::EmptyHost => write!(f, "policy has an empty host"),
            Self::InvalidHost(host) => write!(f, "invalid host {host:?}"),
            Self::InvalidWildcard(host) => write!(
                f,
                "malformed wildcard {host:?}; only `*.` before a name of two or more labels is allowed"
            ),
            Self::NoPorts(host) => write!(f, "host {host:?} has an empty `ports` list"),
            Self::InvalidPort { host, port } => {
                write!(f, "invalid port {port} for host {host:?}; use 1-65535")
            }
            Self::InvalidTarget(target) => {
                write!(f, "invalid destination {target:?}; use host or host:port")
            }
            Self::InjectWildcard(host) => {
                write!(f, "cannot inject into {host:?}; name one exact host")
            }
            Self::InjectNotAllowed(host) => {
                write!(f, "cannot inject into {host:?}; no `allow` rule covers it")
            }
            Self::InvalidHeader(header) => write!(f, "invalid header name {header:?}"),
            Self::ReservedHeader(header) => write!(f, "the header {header:?} cannot be injected"),
            Self::DuplicateInjection { host, header } => {
                write!(f, "header {header:?} is injected twice for {host:?}")
            }
            Self::InvalidEnvName(name) => {
                write!(f, "invalid environment variable name {name:?}")
            }
            Self::ReservedEnvName(name) => {
                write!(f, "the environment variable {name} is set by sour")
            }
            Self::InvalidEnvValue(name) => {
                write!(f, "the value of {name} has a control character")
            }
            Self::EnvReference(name) => write!(
                f,
                "the value of {name} has a `${{{{` reference; `[env]` values are literal"
            ),
        }
    }
}

impl Error for PolicyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read { source, .. } => Some(source),
            _ => None,
        }
    }
}
