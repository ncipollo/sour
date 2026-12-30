//! Applies an image definition: a second boot of the VM being built, behind the proxy.

#[cfg(test)]
mod tests;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::runtime::Runtime;
use tokio::time;

use crate::feature::command::{CommandRunner, DetachedRunner};
use crate::feature::data_dir::{self, data_dir};
use crate::feature::image::ImageError;
use crate::feature::image::definition::{Definition, Shared, Step};
use crate::feature::machine::{Machine, Network, SystemMachine, Vm};
use crate::feature::proxy::mitmdump::{Mitmdump, any_loopback_port};
use crate::feature::proxy::{Proxy, ProxyConfig, ProxyHandle};
use crate::feature::repo::{Checkout, Refresh};
use crate::feature::vm::{Display, RunOptions, VmName, Vms};

/// How long the guest gets to answer, and to shut down.
const BOOT_TIMEOUT: Duration = Duration::from_secs(300);
/// The guest agent answers before the login session has settled.
const SETTLE: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 10 });

/// Runs the definition's steps in the VM `name`, and shuts it down. `base_commit` is the commit
/// of the extended repository that the build started from.
pub fn install(name: &str, definition: &Path, base_commit: Option<&str>) -> Result<(), ImageError> {
    let name = VmName::new(name)?;
    let data_dir = data_dir().ok_or(ImageError::NoHome)?;
    let shared = Shared {
        data_dir: Some(&data_dir),
        refresh: Refresh::Offline,
        commit: base_commit,
    };
    let definition = Definition::load(definition, &shared)?;
    let log_dir = data_dir::new_log_dir(&data_dir, "image-build").map_err(ImageError::Start)?;
    record(&log_dir, definition.checkout.as_ref())?;
    let setup = Setup {
        name,
        definition,
        data_dir,
        log_dir,
    };
    let runtime = Runtime::new().map_err(ImageError::Start)?;
    runtime.block_on(setup.run(&Mitmdump::default(), &SystemMachine, &DetachedRunner))
}

/// Keeps which commit of a repository the build used.
fn record(log_dir: &Path, checkout: Option<&Checkout>) -> Result<(), ImageError> {
    let Some(checkout) = checkout else {
        return Ok(());
    };
    let line = format!("{}\n", checkout.full_name());
    fs::write(log_dir.join("extends.txt"), line).map_err(ImageError::Start)
}

struct Setup {
    name: VmName,
    definition: Definition,
    data_dir: PathBuf,
    /// Keeps the build's request log.
    log_dir: PathBuf,
}

impl Setup {
    async fn run<P: Proxy, M: Machine>(
        &self,
        proxy: &P,
        machine: &M,
        runner: &dyn CommandRunner,
    ) -> Result<(), ImageError> {
        let log_path = self.log_dir.join("requests.jsonl");
        let mut handle = proxy
            .start(ProxyConfig {
                listen: any_loopback_port(),
                policy: self.definition.policy.clone(),
                injected: Vec::new(),
                log_path: log_path.clone(),
                data_dir: self.data_dir.clone(),
            })
            .await?;
        let outcome = self.boot(&mut handle, machine, runner).await;
        handle.stop().await;
        eprintln!("sour: build log kept at {}", log_path.display());
        outcome
    }

    async fn boot<H: ProxyHandle, M: Machine>(
        &self,
        proxy: &mut H,
        machine: &M,
        runner: &dyn CommandRunner,
    ) -> Result<(), ImageError> {
        let (mut network, link) = machine.network(proxy.listen_addr())?;
        let mut options = RunOptions::new(self.name.clone(), link);
        options.display = Display::Headless;
        let log = self.log_dir.join("tart.log");
        options.output = Some(File::create(log).map_err(ImageError::Start)?);
        let mut vm = machine.boot(options).map_err(ImageError::Start)?;
        let failed = |reason: String| Err(ImageError::Vm(reason));
        let outcome = tokio::select! {
            biased;
            outcome = self.apply(machine) => outcome,
            exit = vm.wait() => failed(exit.err().unwrap_or_else(|| "it stopped early".to_owned())),
            status = proxy.wait_exit() => failed(format!("the proxy stopped ({status})")),
            reason = network.wait_failure() => failed(format!("the network failed ({reason})")),
        };
        let outcome = match outcome {
            Ok(()) => self.shut_down(machine, &mut vm).await,
            Err(error) => Err(error),
        };
        if outcome.is_err() {
            // Best effort: the build script deletes the VM. It only must not be left running.
            let _ = Vms::new(runner).stop(&self.name);
            if time::timeout(BOOT_TIMEOUT, vm.wait()).await.is_err() {
                vm.kill();
            }
        }
        outcome
    }

    async fn apply<M: Machine>(&self, machine: &M) -> Result<(), ImageError> {
        time::timeout(BOOT_TIMEOUT, machine.wait_ready(&self.name))
            .await
            .map_err(|_| ImageError::Vm("the guest agent did not answer".to_owned()))?;
        time::sleep(SETTLE).await;
        for step in &self.definition.steps {
            self.apply_step(machine, step).await?;
        }
        Ok(())
    }

    async fn apply_step<M: Machine>(&self, machine: &M, step: &Step) -> Result<(), ImageError> {
        eprintln!("sour: {}", step.label);
        machine
            .execute(&self.name, &step.script)
            .await
            .map_err(|reason| ImageError::Step {
                label: step.label.clone(),
                reason,
            })
    }

    /// A clean shutdown, so that everything installed is on the disk.
    async fn shut_down<M: Machine>(&self, machine: &M, vm: &mut M::Vm) -> Result<(), ImageError> {
        // Its outcome says little: the connection can drop as the guest goes away.
        let _ = time::timeout(BOOT_TIMEOUT, machine.shut_down(&self.name)).await;
        time::timeout(BOOT_TIMEOUT, vm.wait())
            .await
            .map_err(|_| ImageError::Vm("it did not shut down".to_owned()))?
            .map_err(ImageError::Vm)
    }
}
