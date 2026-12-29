use std::error::Error;
use std::fmt;
use std::io;

use crate::feature::doctor::PreflightError;
use crate::feature::network::NetworkError;
use crate::feature::policy::PolicyError;
use crate::feature::proxy::ProxyError;
use crate::feature::secrets::SecretError;
use crate::feature::vm::InvalidVmName;
use crate::feature::vm::tart::TartError;

#[derive(Debug)]
pub enum RunError {
    Preflight(PreflightError),
    NoHome,
    Policy(PolicyError),
    Secret(SecretError),
    Name(InvalidVmName),
    Proxy(ProxyError),
    Tart(TartError),
    Network(NetworkError),
    /// A file or process the run needs could not be created.
    Start(io::Error),
    /// The VM ended with an error.
    Vm(String),
    ProxyDied(String),
    NetworkDied(String),
    /// The policy's variables could not be set in the guest.
    GuestEnv(String),
    Interrupted,
    /// Teardown could not remove the VM.
    Leftover {
        name: String,
        reason: String,
    },
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Preflight(error) => error.fmt(f),
            Self::NoHome => write!(f, "no home directory; set HOME"),
            Self::Policy(error) => error.fmt(f),
            Self::Secret(error) => error.fmt(f),
            Self::Name(error) => error.fmt(f),
            Self::Proxy(error) => error.fmt(f),
            Self::Tart(error) => error.fmt(f),
            Self::Network(error) => error.fmt(f),
            Self::Start(error) => write!(f, "cannot start the run: {error}"),
            Self::Vm(reason) => write!(f, "the VM failed: {reason}"),
            Self::ProxyDied(status) => {
                write!(f, "the proxy stopped ({status}), so the VM was stopped")
            }
            Self::NetworkDied(reason) => {
                write!(f, "the network failed ({reason}), so the VM was stopped")
            }
            Self::GuestEnv(reason) => write!(
                f,
                "cannot set the environment in the VM ({reason}), so it was stopped"
            ),
            Self::Interrupted => write!(f, "interrupted"),
            Self::Leftover { name, reason } => write!(
                f,
                "the VM {name} may remain ({reason}); delete it with `tart delete {name}`"
            ),
        }
    }
}

impl Error for RunError {}

macro_rules! wraps {
    ($variant:ident, $error:ty) => {
        impl From<$error> for RunError {
            fn from(error: $error) -> Self {
                Self::$variant(error)
            }
        }
    };
}

wraps!(Preflight, PreflightError);
wraps!(Policy, PolicyError);
wraps!(Secret, SecretError);
wraps!(Name, InvalidVmName);
wraps!(Proxy, ProxyError);
wraps!(Tart, TartError);
wraps!(Network, NetworkError);
