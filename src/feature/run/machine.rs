//! The virtual network and `tart run`, behind traits so the run flow can be tested without a VM.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::os::unix::net::UnixDatagram;
use std::path::Path;

use tokio::task::{self, JoinHandle};

use crate::feature::network::{NetworkError, VirtualNetwork};
use crate::feature::vm::RunOptions;
use crate::feature::vm::tart::TART;

pub(super) trait Network {
    /// Resolves if the network fails.
    fn wait_failure(&mut self) -> impl Future<Output = String>;
}

pub(super) trait Vm {
    /// Resolves when the VM has ended: `Ok` for a clean shutdown. Safe to cancel and call again.
    fn wait(&mut self) -> impl Future<Output = Result<(), String>>;
    fn kill(&mut self);
}

pub(super) trait Machine {
    type Network: Network;
    type Vm: Vm;

    /// A network relaying to `proxy`, and the guest's end of it.
    fn network(&self, proxy: SocketAddr) -> Result<(Self::Network, UnixDatagram), NetworkError>;

    fn boot(&self, options: RunOptions) -> io::Result<Self::Vm>;
}

pub(super) struct SystemMachine;

impl Machine for SystemMachine {
    type Network = VirtualNetwork;
    type Vm = TartProcess;

    fn network(&self, proxy: SocketAddr) -> Result<(VirtualNetwork, UnixDatagram), NetworkError> {
        VirtualNetwork::start(proxy)
    }

    fn boot(&self, options: RunOptions) -> io::Result<TartProcess> {
        let mut child = options.spawn(Path::new(TART))?;
        let group = libc::pid_t::try_from(child.id()).ok();
        let exit = task::spawn_blocking(move || match child.wait() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(status.to_string()),
            Err(error) => Err(error.to_string()),
        });
        Ok(TartProcess {
            exit: Some(exit),
            result: Ok(()),
            group,
        })
    }
}

impl Network for VirtualNetwork {
    async fn wait_failure(&mut self) -> String {
        VirtualNetwork::wait_failure(self).await
    }
}

/// A running `tart run`.
pub(super) struct TartProcess {
    /// Taken once the process has been reaped.
    exit: Option<JoinHandle<Result<(), String>>>,
    result: Result<(), String>,
    group: Option<libc::pid_t>,
}

impl Vm for TartProcess {
    async fn wait(&mut self) -> Result<(), String> {
        if let Some(exit) = &mut self.exit {
            self.result = exit.await.unwrap_or_else(|error| Err(error.to_string()));
            self.exit = None;
        }
        self.result.clone()
    }

    fn kill(&mut self) {
        // A reaped process's id may belong to someone else by now.
        if let (Some(exit), Some(group)) = (&self.exit, self.group)
            && !exit.is_finished()
        {
            // SAFETY: `killpg` takes no pointers.
            unsafe { libc::killpg(group, libc::SIGKILL) };
        }
    }
}
