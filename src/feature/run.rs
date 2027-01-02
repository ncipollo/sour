//! One disposable VM whose only way out is the policy proxy.
//!
//! The order is fixed: checks, policy, volumes, proxy, clone, network and VM, wait, save if asked, teardown. The VM is not
//! created until the proxy reports that it is enforcing the policy, and if the proxy or the network
//! fails the VM is stopped. Teardown runs on every way out.

mod error;
mod guest_env;
mod guest_volumes;
mod plan;
mod reload;
mod save;
mod session;
mod signals;
#[cfg(test)]
mod tests;

use std::env;
use std::ffi::OsString;
use std::path::PathBuf;

use tokio::runtime::Runtime;

use crate::feature::command::{CommandRunner, DetachedRunner};
use crate::feature::config::Input;
use crate::feature::data_dir::data_dir;
use crate::feature::doctor::Platform;
use crate::feature::machine::{Machine, SystemMachine};
use crate::feature::proxy::Proxy;
use crate::feature::proxy::mitmdump::Mitmdump;
use crate::feature::repo::Refresh;
use crate::feature::secrets::Variables;
use crate::feature::volume::VolumeMount;

pub use error::RunError;
use plan::Plan;
use session::Session;
use signals::Signals;

/// What the user asked for.
#[derive(Debug, Clone)]
pub struct RunRequest {
    /// The policy file, or the config whose `policy` section to use.
    pub policy: Input,
    /// Whether to fetch the repository the policy extends.
    pub refresh: Refresh,
    /// The golden image to clone. Without one, the config's `[run] image`, else the default.
    pub image: Option<String>,
    pub volumes: Vec<VolumeMount>,
    pub headless: bool,
    /// Share the clipboard between the host and the VM.
    pub clipboard: bool,
    pub keep_vm: bool,
    /// Delete VMs that crashed runs left behind, rather than only listing them.
    pub remove_leftovers: bool,
    /// Keep what the run did in an image. Without it the VM is thrown away.
    pub save: Option<SaveRequest>,
}

/// Which image a run is saved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveRequest {
    /// The one the run started from.
    Source,
    /// A new one.
    New(String),
}

/// The things a run acts on.
struct Env<'a, P, M> {
    runner: &'a dyn CommandRunner,
    proxy: P,
    machine: M,
    platform: Platform,
    data_dir: Option<PathBuf>,
    /// The host's environment, where secrets can come from.
    variables: &'a Variables<'a>,
    /// Tells the user how the run is going.
    notify: &'a dyn Fn(&str),
}

/// Runs a VM until it shuts down, something fails, or `sour` is told to stop.
pub fn run(request: &RunRequest) -> Result<(), RunError> {
    let runtime = Runtime::new().map_err(RunError::Start)?;
    let outcome = runtime.block_on(async {
        let signals = Signals::listen().map_err(RunError::Start)?;
        let env = Env {
            // Detached, so that Ctrl-C cannot kill the commands that clean up.
            runner: &DetachedRunner,
            proxy: Mitmdump::default(),
            machine: SystemMachine,
            platform: Platform::current(),
            data_dir: data_dir(),
            variables: &host_variable,
            notify: &print_notice,
        };
        execute(&env, request, signals).await
    });
    // An interrupted run does not wait for a fetch; the watchdog kills it.
    runtime.shutdown_background();
    outcome
}

fn host_variable(name: &str) -> Option<OsString> {
    env::var_os(name)
}

fn print_notice(message: &str) {
    eprintln!("sour: {message}");
}

async fn execute<P: Proxy, M: Machine>(
    env: &Env<'_, P, M>,
    request: &RunRequest,
    mut signals: Signals,
) -> Result<(), RunError> {
    // Preparing runs the policy's secret commands, which can hang.
    let plan = tokio::select! {
        biased;
        () = signals.received() => Err(RunError::Interrupted),
        plan = Plan::prepare(env, request) => plan,
    }?;
    let mut session = Session::new(env.runner, &plan, env.notify, env.variables);
    // Losing this race drops the launch where it stands; what it created stays in the session.
    let outcome = tokio::select! {
        biased;
        () = signals.received() => Err(RunError::Interrupted),
        outcome = session.supervise(&env.proxy, &env.machine) => outcome,
    };
    let outcome = match outcome {
        Ok(()) => session.save().await,
        failed => failed,
    };
    let cleanup = session.teardown(&env.machine).await;
    outcome.and(cleanup)
}
