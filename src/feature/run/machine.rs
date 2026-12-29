//! The virtual network and `tart run`, behind traits so the run flow can be tested without a VM.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::os::unix::net::UnixDatagram;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use tokio::task::{self, JoinHandle};
use tokio::time;

use crate::feature::network::{NetworkError, VirtualNetwork};
use crate::feature::vm::tart::TART;
use crate::feature::vm::{RunOptions, VmName};
use crate::feature::watchdog::{self, Guard, Scope};

const READY_INTERVAL: Duration = Duration::from_secs(2);
/// Keeps one hung `tart exec` from hiding that the guest has come up.
const READY_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(10);
const APPLY_TIMEOUT: Duration = Duration::from_secs(30);
const SHUTDOWN_SCRIPT: &str = "sudo -n /sbin/shutdown -h now\n";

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

    /// Resolves once `tart exec` reaches the guest, which may be never. Safe to cancel.
    fn wait_ready(&self, name: &VmName) -> impl Future<Output = ()>;

    /// Runs `script` in a guest that is ready. Safe to cancel.
    fn apply(&self, name: &VmName, script: &str) -> impl Future<Output = Result<(), String>>;

    /// Asks a guest that is ready to shut down. Safe to cancel.
    fn shut_down(&self, name: &VmName) -> impl Future<Output = Result<(), String>>;
}

pub(super) struct SystemMachine;

impl Machine for SystemMachine {
    type Network = VirtualNetwork;
    type Vm = TartProcess;

    fn network(&self, proxy: SocketAddr) -> Result<(VirtualNetwork, UnixDatagram), NetworkError> {
        VirtualNetwork::start(proxy)
    }

    fn boot(&self, options: RunOptions) -> io::Result<TartProcess> {
        let (mut child, guard) = options.spawn(Path::new(TART))?;
        let group = libc::pid_t::try_from(child.id()).ok();
        let exit = task::spawn_blocking(move || {
            let result = child.wait();
            // Held until now, so that `tart` dies with `sour` even if nothing waits for it.
            guard.release();
            match result {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => Err(status.to_string()),
                Err(error) => Err(error.to_string()),
            }
        });
        Ok(TartProcess {
            exit: Some(exit),
            result: Ok(()),
            group,
        })
    }

    async fn wait_ready(&self, name: &VmName) {
        while !guest_answers(name).await {
            time::sleep(READY_INTERVAL).await;
        }
    }

    async fn apply(&self, name: &VmName, script: &str) -> Result<(), String> {
        time::timeout(APPLY_TIMEOUT, pipe_to_guest(name, script))
            .await
            .unwrap_or_else(|_| Err("`tart exec` did not finish".to_owned()))
    }

    async fn shut_down(&self, name: &VmName) -> Result<(), String> {
        pipe_to_guest(name, SHUTDOWN_SCRIPT).await
    }
}

/// The script goes on standard input, so that it is not in the arguments of a host process.
async fn pipe_to_guest(name: &VmName, script: &str) -> Result<(), String> {
    let describe = |error: io::Error| format!("cannot run `tart exec`: {error}");
    let mut command = Command::new(TART);
    command
        .args(["exec", "-i", name.as_str(), "bash", "-s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let watch = watchdog::watch(command.as_std_mut(), Scope::Group).map_err(describe)?;
    let mut child = command.spawn().map_err(describe)?;
    let guard = child.id().map(|id| watch.guard(id));
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(script.as_bytes()).await.map_err(describe)?;
    }
    let output = child.wait_with_output().await.map_err(describe)?;
    guard.into_iter().for_each(Guard::release);
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let reason = stderr.trim().lines().last();
    Err(reason.map_or_else(|| output.status.to_string(), str::to_owned))
}

/// Not through `CommandRunner`, which would block the run while the command is under way.
async fn guest_answers(name: &VmName) -> bool {
    let mut command = Command::new(TART);
    command
        .args(["exec", name.as_str(), "true"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // As with `tart run`, a terminal's Ctrl-C should reach only `sour`.
    let Ok(watch) = watchdog::watch(command.as_std_mut(), Scope::Group) else {
        return false;
    };
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let guard = child.id().map(|id| watch.guard(id));
    let status = time::timeout(READY_ATTEMPT_TIMEOUT, child.wait()).await;
    let Ok(status) = status else {
        // Dropping the guard kills an attempt that hangs.
        return false;
    };
    guard.into_iter().for_each(Guard::release);
    status.is_ok_and(|status| status.success())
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
