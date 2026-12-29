use std::error::Error;
use std::fmt;
use std::io;
use std::process::ExitStatus;

use crate::feature::doctor::PreflightError;
use crate::feature::network::NetworkError;
use crate::feature::proxy::ProxyError;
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
    Name(InvalidVmName),
    /// The VM being provisioned stopped with an error.
    Vm(String),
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
            Self::Name(error) => error.fmt(f),
            Self::Vm(reason) => write!(f, "the VM failed: {reason}"),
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
