//! Follows the policy while a run is active, so that an edit applies without losing the VM.
//!
//! The files are read again when their contents change. A policy that does not load, compile or
//! resolve its secrets is refused, and the one in force stays: a reload never opens access that
//! nothing asked for. What it does not follow, because it cannot change:
//!
//! - a repository the policy `extends`, which changes only on a fetch (`--refresh`);
//! - `[env]`, which is set in the guest once, at the start.
//!
//! Connections that were open keep going, but every request on them is decided by the new policy.

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::task;
use tokio::time;

use crate::feature::config::{Config, Input};
use crate::feature::policy::{self, Loaded};
use crate::feature::proxy::Reload;
use crate::feature::repo::Refresh;
use crate::feature::run::RunError;
use crate::feature::run::plan::{self, Plan};
use crate::feature::secrets::{Injector, Variables};

/// How often the files are looked at, and how long they must stay the same for an edit to count
/// as finished. Short under test.
const POLL: Duration = limit(1000);
const SETTLE: Duration = limit(300);
/// The reason of a failure in the request log stops here.
const MAX_REASON: usize = 500;

const fn limit(millis: u64) -> Duration {
    if cfg!(test) {
        Duration::from_millis(millis / 50)
    } else {
        Duration::from_millis(millis)
    }
}

const FAILED: &str = "policy_reload_failed";

/// The contents of every file that the policy is made of.
pub(super) type Fingerprint = Vec<(PathBuf, Option<[u8; 32]>)>;

/// Watches the policy for as long as it is polled, which is until the run ends.
pub(super) async fn follow<R: Reload>(
    plan: &Plan,
    reloader: &R,
    variables: &Variables<'_>,
    notify: &dyn Fn(&str),
) -> Infallible {
    let mut env = plan.env.clone();
    // From before the policy was read, so that an edit made since is not missed.
    let mut seen = plan.policy_seen.clone();
    loop {
        time::sleep(POLL).await;
        let now = fingerprint(&plan.policy_input).await;
        if now == seen {
            continue;
        }
        seen = settled(&plan.policy_input, now).await;
        let outcome = reload(plan, reloader, variables, notify, &mut env).await;
        match outcome {
            Ok(()) => notify("reloaded the policy"),
            Err(error) => refuse(plan, notify, &error).await,
        }
    }
}

/// Waits out an editor that writes in bursts.
async fn settled(input: &Input, mut latest: Fingerprint) -> Fingerprint {
    loop {
        time::sleep(SETTLE).await;
        let again = fingerprint(input).await;
        if again == latest {
            return latest;
        }
        latest = again;
    }
}

async fn reload<R: Reload>(
    plan: &Plan,
    reloader: &R,
    variables: &Variables<'_>,
    notify: &dyn Fn(&str),
    env: &mut BTreeMap<String, String>,
) -> Result<(), RunError> {
    // From the cache: the repository was fetched when the run started.
    let loaded = plan::load_policy(&plan.policy_input, Refresh::Offline, &plan.data_dir).await?;
    for notice in loaded.notices() {
        notify(&notice);
    }
    let Loaded { policy: source, .. } = loaded;
    let policy = policy::compile(&source)?;
    if policy.allows_every_host() {
        notify(plan::ALLOWS_EVERY_HOST);
    }
    // Runs the commands of the new rules. If one fails, nothing has changed yet.
    let injector = Injector::prepare(&source.inject, &policy.inject, variables).await?;
    reloader.apply(&policy, Arc::new(injector))?;
    if source.env != *env {
        notify("[env] changed: the VM keeps the variables it started with");
        *env = source.env;
    }
    Ok(())
}

/// Says that the policy in force stays, on the terminal and in the request log.
async fn refuse(plan: &Plan, notify: &dyn Fn(&str), error: &RunError) {
    notify(&format!(
        "did not reload the policy, the previous one stays in force: {error}"
    ));
    let mut reason = error.to_string();
    reason.truncate(reason.floor_char_boundary(MAX_REASON));
    let recorded = plan
        .requests
        .record_event(&plan.run_id, FAILED, &reason)
        .await;
    if let Err(error) = recorded {
        eprintln!("sour: {error}");
    }
}

pub(super) async fn fingerprint(input: &Input) -> Fingerprint {
    let input = input.clone();
    // Off the async threads: the files are small, but the disk may not be.
    let read = task::spawn_blocking(move || read_all(&input));
    read.await.unwrap_or_default()
}

fn read_all(input: &Input) -> Fingerprint {
    let hash = |path: &PathBuf| {
        fs::read(path)
            .ok()
            .map(|bytes| Sha256::digest(bytes).into())
    };
    let files = watched(input);
    files
        .into_iter()
        .map(|path| {
            let hashed = hash(&path);
            (path, hashed)
        })
        .collect()
}

/// The files the policy is read from on this machine.
fn watched(input: &Input) -> Vec<PathBuf> {
    let mut files = match input {
        Input::File(path) => {
            let included = policy::included_files(path);
            [vec![path.clone()], included].concat()
        }
        Input::Config(path) => match Config::load(path) {
            Ok(config) => config.policy_files(),
            // Edited into something that does not load: the next edit is what to wait for.
            Err(_) => vec![path.clone()],
        },
    };
    files.sort();
    files.dedup();
    files
}
