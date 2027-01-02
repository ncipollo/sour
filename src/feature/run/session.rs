//! What a run has created, so that all of it can be taken down again.

use std::cell::Cell;
use std::fs::File;
use std::future;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::task;
use tokio::time;

use crate::feature::command::CommandRunner;
use crate::feature::machine::{Machine, Network, Vm};
use crate::feature::proxy::mitmdump::any_loopback_port;
use crate::feature::proxy::{Proxy, ProxyConfig, ProxyHandle};
use crate::feature::request_log;
use crate::feature::run::RunError;
use crate::feature::run::guest_env;
use crate::feature::run::guest_volumes;
use crate::feature::run::plan::Plan;
use crate::feature::run::reload;
use crate::feature::run::save;
use crate::feature::secrets::Variables;
use crate::feature::vm::{Disk, RunOptions, Vms};

/// How long `tart run` gets to end after its VM was stopped.
const EXIT_TIMEOUT: Duration = Duration::from_secs(30);
/// How long the command that shuts the guest down gets, and then the guest itself.
const SHUTDOWN_COMMAND_TIMEOUT: Duration = shutdown_limit(10);
const SHUTDOWN_TIMEOUT: Duration = shutdown_limit(60);

/// Short under test, so that a guest that never shuts down does not stall it.
const fn shutdown_limit(seconds: u64) -> Duration {
    if cfg!(test) {
        Duration::from_millis(seconds)
    } else {
        Duration::from_secs(seconds)
    }
}

pub(super) struct Session<'a, H: ProxyHandle, N, V> {
    vms: Vms<'a>,
    plan: &'a Plan,
    notify: &'a dyn Fn(&str),
    variables: &'a Variables<'a>,
    proxy: Option<H>,
    /// Swaps the policy of the proxy, once it runs.
    reloader: Option<H::Reloader>,
    network: Option<N>,
    vm: Option<V>,
    /// Set before cloning, so a half-made clone is removed too.
    cloned: bool,
    /// Whether the guest has answered, and so can be asked to shut down.
    answered: Cell<bool>,
}

impl<'a, H: ProxyHandle, N: Network, V: Vm> Session<'a, H, N, V> {
    pub(super) fn new(
        runner: &'a dyn CommandRunner,
        plan: &'a Plan,
        notify: &'a dyn Fn(&str),
        variables: &'a Variables<'a>,
    ) -> Self {
        Self {
            vms: Vms::new(runner),
            plan,
            notify,
            variables,
            proxy: None,
            reloader: None,
            network: None,
            vm: None,
            cloned: false,
            answered: Cell::new(false),
        }
    }

    /// Creates the proxy, the VM and its network, then waits for the first of them to end.
    pub(super) async fn supervise<P, M>(&mut self, proxy: &P, machine: &M) -> Result<(), RunError>
    where
        P: Proxy<Handle = H>,
        M: Machine<Network = N, Vm = V>,
    {
        let listen = self.start_proxy(proxy).await?;
        self.cloned = true;
        self.vms.clone_vm(&self.plan.image, self.plan.vm.name())?;
        // Lets a signal that arrived while cloning stop the run before the VM starts.
        task::yield_now().await;
        self.boot(machine, listen)?;
        (self.notify)(&format!("started VM {}", self.plan.vm.name().as_str()));
        self.wait(machine).await
    }

    async fn start_proxy<P: Proxy<Handle = H>>(
        &mut self,
        proxy: &P,
    ) -> Result<SocketAddr, RunError> {
        let handle = proxy
            .start(ProxyConfig {
                listen: any_loopback_port(),
                policy: self.plan.policy.clone(),
                injector: Some(self.plan.injector.clone()),
                status_path: self.plan.status_path(),
                recording: Some(self.plan.recording()),
                data_dir: self.plan.data_dir.clone(),
            })
            .await?;
        let listen = handle.listen_addr();
        self.reloader = Some(handle.reloader());
        self.proxy = Some(handle);
        Ok(listen)
    }

    fn boot<M: Machine<Network = N, Vm = V>>(
        &mut self,
        machine: &M,
        proxy: SocketAddr,
    ) -> Result<(), RunError> {
        let (network, link) = machine.network(proxy)?;
        self.network = Some(network);
        let mut options = RunOptions::new(self.plan.vm.name().clone(), link);
        options.display = self.plan.display;
        options.clipboard = self.plan.clipboard;
        if self.plan.clipboard {
            eprintln!("sour: the clipboard is shared: the VM can read what you copy");
        }
        let disks = self.plan.disks.iter().map(Disk::try_clone);
        options.disks = disks.collect::<io::Result<_>>().map_err(RunError::Start)?;
        options.output = Some(File::create(self.tart_log()).map_err(RunError::Start)?);
        self.vm = Some(machine.boot(options).map_err(RunError::Start)?);
        Ok(())
    }

    async fn wait<M: Machine>(&mut self, machine: &M) -> Result<(), RunError> {
        let (Some(proxy), Some(network), Some(vm), Some(reloader)) = (
            &mut self.proxy,
            &mut self.network,
            &mut self.vm,
            &self.reloader,
        ) else {
            return Ok(());
        };
        let log = self.plan.run_dir.join("tart.log");
        tokio::select! {
            // A VM that shut down takes its link with it, so it is looked at first.
            biased;
            exit = vm.wait() => exit.map_err(|status| vm_error(&status, &log)),
            status = proxy.wait_exit() => Err(RunError::ProxyDied(status)),
            reason = network.wait_failure() => Err(RunError::NetworkDied(reason)),
            error = set_up_guest(machine, self.plan, &self.answered, self.notify) => Err(error),
            never = reload::follow(self.plan, reloader, self.variables, self.notify) => match never {},
        }
    }

    fn tart_log(&self) -> PathBuf {
        self.plan.run_dir.join("tart.log")
    }

    /// Keeps the VM as an image, if the run asked for that. Only for a run that ended well.
    pub(super) async fn save(&mut self) -> Result<(), RunError> {
        let Some(save) = &self.plan.save else {
            return Ok(());
        };
        if !save::guest_shut_down(&self.tart_log()) {
            return Err(RunError::NotShutDown);
        }
        let stored = save.store(&self.vms, &self.plan.vm, &self.plan.data_dir);
        // Saved, the VM is now the image. Unsaved, it is the only copy of what the run did.
        self.cloned = false;
        let name = self.plan.vm.name().as_str();
        let replaced = stored.map_err(|error| RunError::NotSaved {
            name: name.to_owned(),
            reason: error.to_string(),
        })?;
        (self.notify)(&format!("saved the VM to the image {}", save.image()));
        let image = save.image().to_string();
        self.plan
            .requests
            .set_saved_to(&self.plan.run_id, &image)
            .await?;
        if let Some(old) = replaced {
            let old = old.as_str();
            (self.notify)(&format!("remove the old image with `tart delete {old}`"));
        }
        Ok(())
    }

    /// Stops the VM, deletes it, stops the proxy and says where the log is.
    pub(super) async fn teardown<M>(mut self, machine: &M) -> Result<(), RunError>
    where
        M: Machine<Network = N, Vm = V>,
    {
        self.shut_down_guest(machine).await;
        let removed = self.remove_vm().await;
        if let Some(proxy) = self.proxy.take() {
            proxy.stop().await;
            if let Err(error) = self.plan.requests.end_run(&self.plan.run_id).await {
                eprintln!("sour: {error}");
            }
            eprintln!(
                "sour: requests recorded as run {} in {}",
                self.plan.run_id,
                request_log::db_path(&self.plan.data_dir).display()
            );
        }
        // Only now, so the VM never loses its link while it is still meant to have one.
        drop(self.network.take());
        removed
    }

    /// Lets the guest write out what it holds for its volumes before `tart stop` cuts it off.
    async fn shut_down_guest<M: Machine>(&mut self, machine: &M) {
        let writes = self.plan.disks.iter().any(|disk| !disk.read_only);
        let Some(vm) = &mut self.vm else { return };
        if !writes || !self.answered.get() {
            return;
        }
        // Already over, so there is nothing left to ask.
        if time::timeout(Duration::ZERO, vm.wait()).await.is_ok() {
            return;
        }
        let asked = time::timeout(
            SHUTDOWN_COMMAND_TIMEOUT,
            machine.shut_down(self.plan.vm.name()),
        );
        // Its outcome says little: the connection can drop as the guest goes away.
        let _ = asked.await;
        if time::timeout(SHUTDOWN_TIMEOUT, vm.wait()).await.is_err() {
            (self.notify)("the VM did not shut down; recent writes to its volumes may be lost");
        }
    }

    async fn remove_vm(&mut self) -> Result<(), RunError> {
        if !self.cloned {
            return Ok(());
        }
        let name = self.plan.vm.name();
        let stopped = self.vms.stop(name);
        if let Some(mut vm) = self.vm.take()
            && time::timeout(EXIT_TIMEOUT, vm.wait()).await.is_err()
        {
            vm.kill();
        }
        let name = name.as_str();
        let removed = if self.plan.keep_vm {
            eprintln!("sour: kept the VM {name}; delete it with `tart delete {name}`");
            stopped
        } else {
            // Deleting is what matters; a failed stop counts only if the VM survives it.
            self.vms
                .delete(&self.plan.vm)
                .or_else(|error| stopped.and(Err(error)))
        };
        removed.map_err(|error| RunError::Leftover {
            name: name.to_owned(),
            reason: error.to_string(),
        })
    }
}

/// Once the guest can be reached, waits for its volumes, sets its variables and reports that it is
/// ready. Resolves only on failure, so a run that goes well is not ended by it.
async fn set_up_guest<M: Machine>(
    machine: &M,
    plan: &Plan,
    answered: &Cell<bool>,
    notify: &dyn Fn(&str),
) -> RunError {
    let name = plan.vm.name();
    machine.wait_ready(name).await;
    answered.set(true);
    if !plan.volumes.is_empty()
        && let Err(reason) = machine
            .apply(name, &guest_volumes::script(&plan.volumes))
            .await
    {
        return RunError::VolumeMount(reason);
    }
    if !plan.env.is_empty()
        && let Err(reason) = machine
            .apply(name, &guest_env::script(&plan.env, plan.save.is_some()))
            .await
    {
        return RunError::GuestEnv(reason);
    }
    notify("VM ready");
    future::pending().await
}

/// Adds what `tart` said, such as that two VMs are already running.
fn vm_error(status: &str, log: &Path) -> RunError {
    let output = std::fs::read_to_string(log).unwrap_or_default();
    let reason = output
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .map_or_else(|| status.to_owned(), |line| line.trim().to_owned());
    RunError::Vm(reason)
}
