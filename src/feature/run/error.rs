use std::error::Error;
use std::fmt;
use std::io;

use crate::feature::doctor::PreflightError;
use crate::feature::network::NetworkError;
use crate::feature::policy::PolicyError;
use crate::feature::proxy::ProxyError;
use crate::feature::secrets::SecretError;
use crate::feature::storage::StorageError;
use crate::feature::vm::InvalidVmName;
use crate::feature::vm::tart::TartError;
use crate::feature::volume::VolumeError;

#[derive(Debug)]
pub enum RunError {
    Preflight(PreflightError),
    NoHome,
    Policy(PolicyError),
    Secret(SecretError),
    Name(InvalidVmName),
    Proxy(ProxyError),
    Tart(TartError),
    Volume(VolumeError),
    Storage(StorageError),
    Network(NetworkError),
    /// A file or process the run needs could not be created.
    Start(io::Error),
    /// The VM ended with an error.
    Vm(String),
    ProxyDied(String),
    NetworkDied(String),
    /// The policy's variables could not be set in the guest.
    GuestEnv(String),
    /// A volume did not show up in the guest.
    VolumeMount(String),
    Interrupted,
    /// Teardown could not remove the VM.
    Leftover {
        name: String,
        reason: String,
    },
}

impl RunError {
    /// The error from another part of `sour`, whose message needs nothing added.
    fn wrapped(&self) -> Option<&dyn fmt::Display> {
        match self {
            Self::Preflight(error) => Some(error),
            Self::Policy(error) => Some(error),
            Self::Secret(error) => Some(error),
            Self::Name(error) => Some(error),
            Self::Proxy(error) => Some(error),
            Self::Tart(error) => Some(error),
            Self::Volume(error) => Some(error),
            Self::Storage(error) => Some(error),
            Self::Network(error) => Some(error),
            _ => None,
        }
    }

    /// The message for a failure of the run itself.
    fn describe(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHome => write!(f, "no home directory; set HOME"),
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
            Self::VolumeMount(reason) => write!(
                f,
                "a volume is not available in the VM ({reason}), so it was stopped; an earlier \
                 run may have renamed or reformatted it"
            ),
            Self::Interrupted => write!(f, "interrupted"),
            Self::Leftover { name, reason } => write!(
                f,
                "the VM {name} may remain ({reason}); delete it with `tart delete {name}`"
            ),
            // The wrapped errors, which `fmt` handles.
            other => write!(f, "{other:?}"),
        }
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.wrapped() {
            Some(error) => error.fmt(f),
            None => self.describe(f),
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
wraps!(Volume, VolumeError);
wraps!(Storage, StorageError);
wraps!(Network, NetworkError);
