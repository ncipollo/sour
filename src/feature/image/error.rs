use std::error::Error;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitStatus;

use crate::feature::config::ConfigError;
use crate::feature::doctor::PreflightError;
use crate::feature::network::NetworkError;
use crate::feature::policy::PolicyError;
use crate::feature::proxy::ProxyError;
use crate::feature::repo::RepoError;
use crate::feature::request_log::RequestLogError;
use crate::feature::vm::InvalidVmName;

#[derive(Debug)]
pub enum ImageError {
    Preflight(PreflightError),
    /// The build script, or the runtime it needs, could not be started.
    Start(io::Error),
    /// The build script failed and has already said why.
    Script(ExitStatus),
    NoHome,
    Proxy(ProxyError),
    Network(NetworkError),
    Requests(RequestLogError),
    Name(InvalidVmName),
    /// The VM being provisioned stopped with an error.
    Vm(String),
    /// The image definition, or a script it names, cannot be read.
    Read {
        path: PathBuf,
        source: io::Error,
    },
    /// The image definition is wrong.
    Definition(String),
    /// Its rules are.
    Rules(PolicyError),
    /// The repository it extends cannot be used.
    Repo(RepoError),
    /// The config it is in cannot be used.
    Config(ConfigError),
    /// Something it installs failed.
    Step {
        label: String,
        reason: String,
    },
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Preflight(error) => error.fmt(f),
            Self::Start(error) => write!(f, "cannot start the image build: {error}"),
            Self::Script(status) => write!(f, "the image build failed ({status})"),
            Self::NoHome => write!(f, "no home directory; set HOME"),
            Self::Proxy(error) => error.fmt(f),
            Self::Network(error) => error.fmt(f),
            Self::Requests(error) => error.fmt(f),
            Self::Name(error) => error.fmt(f),
            Self::Vm(reason) => write!(f, "the VM failed: {reason}"),
            Self::Read { path, source } => write!(f, "cannot read {path:?}: {source}"),
            Self::Definition(reason) => write!(f, "invalid image definition: {reason}"),
            Self::Rules(error) => write!(f, "invalid image definition: {error}"),
            Self::Repo(error) => write!(f, "{error}"),
            Self::Config(error) => error.fmt(f),
            Self::Step { label, reason } => write!(f, "{label} failed: {reason}"),
        }
    }
}

impl Error for ImageError {}

impl From<PreflightError> for ImageError {
    fn from(error: PreflightError) -> Self {
        Self::Preflight(error)
    }
}

impl From<ProxyError> for ImageError {
    fn from(error: ProxyError) -> Self {
        Self::Proxy(error)
    }
}

impl From<RequestLogError> for ImageError {
    fn from(error: RequestLogError) -> Self {
        Self::Requests(error)
    }
}

impl From<NetworkError> for ImageError {
    fn from(error: NetworkError) -> Self {
        Self::Network(error)
    }
}

impl From<InvalidVmName> for ImageError {
    fn from(error: InvalidVmName) -> Self {
        Self::Name(error)
    }
}

impl From<RepoError> for ImageError {
    fn from(error: RepoError) -> Self {
        Self::Repo(error)
    }
}

impl From<PolicyError> for ImageError {
    fn from(error: PolicyError) -> Self {
        Self::Rules(error)
    }
}

impl From<ConfigError> for ImageError {
    fn from(error: ConfigError) -> Self {
        Self::Config(error)
    }
}
