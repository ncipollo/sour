//! One disposable VM whose only way out is the policy proxy.
//!
//! The order is fixed: checks, policy, proxy, clone, network and VM, wait, teardown. The VM is not
//! created until the proxy reports that it is enforcing the policy, and if the proxy or the network
//! fails the VM is stopped. Teardown runs on every way out.

mod error;
mod machine;
mod plan;
mod session;
mod signals;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use tokio::runtime::Runtime;

use crate::feature::command::{CommandRunner, DetachedRunner};
use crate::feature::data_dir::data_dir;
use crate::feature::doctor::Platform;
use crate::feature::proxy::Proxy;
use crate::feature::proxy::mitmdump::Mitmdump;

pub use error::RunError;
use machine::{Machine, SystemMachine};
use plan::Plan;
use session::Session;
use signals::Signals;

/// What the user asked for.
#[derive(Debug, Clone)]
pub struct RunRequest {
    pub policy: PathBuf,
    /// The golden image to clone.
    pub image: String,
    pub headless: bool,
    pub keep_vm: bool,
    /// Delete VMs that crashed runs left behind, rather than only listing them.
    pub remove_leftovers: bool,
}

/// The things a run acts on.
struct Env<'a, P, M> {
    runner: &'a dyn CommandRunner,
    proxy: P,
    machine: M,
    platform: Platform,
    data_dir: Option<PathBuf>,
}

/// Runs a VM until it shuts down, something fails, or `sour` is told to stop.
pub fn run(request: &RunRequest) -> Result<(), RunError> {
    let runtime = Runtime::new().map_err(RunError::Start)?;
    runtime.block_on(async {
        let signals = Signals::listen().map_err(RunError::Start)?;
        let env = Env {
            // Detached, so that Ctrl-C cannot kill the commands that clean up.
            runner: &DetachedRunner,
            proxy: Mitmdump::default(),
            machine: SystemMachine,
            platform: Platform::current(),
            data_dir: data_dir(),
        };
        execute(&env, request, signals).await
    })
}

async fn execute<P: Proxy, M: Machine>(
    env: &Env<'_, P, M>,
    request: &RunRequest,
    mut signals: Signals,
) -> Result<(), RunError> {
    let plan = Plan::prepare(env.runner, &env.platform, env.data_dir.clone(), request)?;
    let mut session = Session::new(env.runner, &plan);
    // Losing this race drops the launch where it stands; what it created stays in the session.
    let outcome = tokio::select! {
        biased;
        () = signals.received() => Err(RunError::Interrupted),
        outcome = session.supervise(&env.proxy, &env.machine) => outcome,
    };
    let cleanup = session.teardown().await;
    outcome.and(cleanup)
}
