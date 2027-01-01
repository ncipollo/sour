//! Applies an image definition: a second boot of the VM being built, behind the proxy.

#[cfg(test)]
mod tests;

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::runtime::Runtime;
use tokio::time;

use crate::feature::command::{CommandRunner, DetachedRunner};
use crate::feature::config::Input;
use crate::feature::data_dir::{self, data_dir};
use crate::feature::image::definition::{Definition, Shared, Step};
use crate::feature::image::{ImageError, no_image};
use crate::feature::machine::{Machine, Network, SystemMachine, Vm};
use crate::feature::proxy::mitmdump::{Mitmdump, any_loopback_port};
use crate::feature::proxy::{Proxy, ProxyConfig, ProxyHandle, Recording};
use crate::feature::repo::{Checkout, Refresh};
use crate::feature::request_log::{self, RequestLog, RunKind, RunRecord};
use crate::feature::vm::{Display, RunOptions, THROWAWAY_PREFIX, ThrowawayName, VmName, Vms};

/// How long the guest gets to answer, and to shut down.
const BOOT_TIMEOUT: Duration = Duration::from_secs(300);
/// The guest agent answers before the login session has settled.
const SETTLE: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 10 });

/// Runs the definition's steps in the VM `name`, and shuts it down. `base_commit` is the commit
/// of the extended repository that the build started from.
pub fn install(
    name: &str,
    input: &Input,
    base_commit: Option<&str>,
    final_name: Option<&str>,
) -> Result<(), ImageError> {
    let name = VmName::new(name)?;
    let data_dir = data_dir().ok_or(ImageError::NoHome)?;
    let shared = Shared {
        data_dir: Some(&data_dir),
        refresh: Refresh::Offline,
        commit: base_commit,
        base: None,
    };
    let (definition, definition_path) = match input {
        Input::File(path) => (Definition::load(path, &shared)?, path),
        Input::Config(path) => {
            let definition = Definition::load_config(path, &shared)?;
            (definition.ok_or_else(|| no_image(path))?, path)
        }
    };
    let run_id = build_id();
    let log_dir = data_dir::new_log_dir(&data_dir, &run_id).map_err(ImageError::Start)?;
    record(&log_dir, definition.checkout.as_ref())?;
    let image = final_name.map_or_else(|| Ok(name.clone()), VmName::new)?;
    let setup = Setup {
        run_id,
        image: image.as_str().to_owned(),
        policy: definition_path.display().to_string(),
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
    /// Names this build in the request database.
    run_id: String,
    /// The image being built, which is not the name of the VM until the build is over.
    image: String,
    /// The image definition file.
    policy: String,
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
        let requests = RequestLog::open(&self.data_dir).await?;
        requests
            .start_run(&RunRecord {
                run_id: self.run_id.clone(),
                kind: RunKind::ImageBuild,
                image: self.image.clone(),
                policy: self.policy.clone(),
            })
            .await?;
        let status_path = self.log_dir.join("ready.jsonl");
        let mut handle = proxy
            .start(ProxyConfig {
                listen: any_loopback_port(),
                policy: self.definition.policy.clone(),
                injected: Vec::new(),
                status_path: status_path.clone(),
                recording: Some(Recording {
                    db_path: request_log::db_path(&self.data_dir),
                    run_id: self.run_id.clone(),
                }),
                data_dir: self.data_dir.clone(),
            })
            .await?;
        let outcome = self.boot(&mut handle, machine, runner).await;
        handle.stop().await;
        if let Err(error) = requests.end_run(&self.run_id).await {
            eprintln!("sour: {error}");
        }
        eprintln!("sour: build recorded as run {}", self.run_id);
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

/// A unique id, which is also the build's folder name.
fn build_id() -> String {
    let vm = ThrowawayName::generate();
    let id = vm.name().as_str().trim_start_matches(THROWAWAY_PREFIX);
    format!("image-build-{id}")
}
