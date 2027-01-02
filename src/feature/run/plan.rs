//! Everything settled before anything is created: checks, leftovers, policy and names.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::task;

use crate::feature::config::{Config, ConfigError, Input};
use crate::feature::data_dir;
use crate::feature::doctor::{self, Context};
use crate::feature::policy::{self, CompiledPolicy, Injection, Loaded};
use crate::feature::proxy::Recording;
use crate::feature::repo::{Checkout, Refresh};
use crate::feature::request_log::{self, RequestLog, RunKind, RunRecord};
use crate::feature::run::reload::{self, Fingerprint};
use crate::feature::run::save::Save;
use crate::feature::run::{Env, RunError, RunRequest};
use crate::feature::secrets::{Injector, Variables};
use crate::feature::storage;
use crate::feature::vm::{Disk, Display, THROWAWAY_PREFIX, ThrowawayName, VmName, Vms};
use crate::feature::volume::{VolumeMount, Volumes};

pub(super) const ALLOWS_EVERY_HOST: &str =
    "the policy allows every host name (`*`), except what `deny` rules cover";

pub(super) struct Plan {
    pub policy: CompiledPolicy,
    /// The value of each of the policy's inject rules, for when a request needs it.
    pub injector: Arc<Injector>,
    /// What the policy was read from, which a run follows.
    pub policy_input: Input,
    /// What the files were like just before the policy was read.
    pub policy_seen: Fingerprint,
    /// The policy's `[env]` table.
    pub env: BTreeMap<String, String>,
    pub image: VmName,
    pub volumes: Vec<VolumeMount>,
    /// The volumes' images, locked for as long as the plan lives.
    pub disks: Vec<Disk>,
    pub vm: ThrowawayName,
    pub display: Display,
    pub clipboard: bool,
    pub keep_vm: bool,
    pub save: Option<Save>,
    pub data_dir: PathBuf,
    /// Holds this run's logs. It outlives the VM.
    pub run_dir: PathBuf,
    /// This run, in the request database.
    pub run_id: String,
    pub requests: RequestLog,
}

impl Plan {
    pub(super) async fn prepare<P, M>(
        env: &Env<'_, P, M>,
        request: &RunRequest,
    ) -> Result<Self, RunError> {
        let image_name = resolve_image(request)?;
        doctor::require_for_run(&Context {
            runner: env.runner,
            platform: env.platform.clone(),
            data_dir: env.data_dir.clone(),
            image: image_name.clone(),
        })?;
        let data_dir = env.data_dir.clone().ok_or(RunError::NoHome)?;
        handle_leftovers(&Vms::new(env.runner), request.remove_leftovers)?;
        let image = VmName::new(&image_name)?;
        let save = request.save.as_ref();
        let save = save
            .map(|to| Save::prepare(&Vms::new(env.runner), to, &image))
            .transpose()?;
        let policy_seen = reload::fingerprint(&request.policy).await;
        let loaded = load_policy(&request.policy, request.refresh, &data_dir).await?;
        for notice in loaded.notices() {
            (env.notify)(&notice);
        }
        let Loaded {
            policy: source,
            checkout,
            ..
        } = loaded;
        let policy = policy::compile(&source)?;
        if policy.allows_every_host() {
            (env.notify)(ALLOWS_EVERY_HOST);
        }
        // Like the secrets, before anything is created.
        let volumes = storage::volumes_dir(&data_dir)?;
        let disks = Volumes::new(env.runner, volumes).open(&request.volumes)?;
        // Before anything is created, so that a missing secret leaves nothing behind.
        let injector = injector(&source.inject, &policy, env.variables).await?;
        let vm = ThrowawayName::generate();
        let run_id = run_id(&vm);
        let run_dir = create_run_dir(&data_dir, &run_id)?;
        let requests = RequestLog::open(&data_dir).await?;
        requests
            .start_run(&RunRecord {
                run_id: run_id.clone(),
                kind: RunKind::Run,
                image: image.as_str().to_owned(),
                policy: request.policy.path().display().to_string(),
            })
            .await?;
        record(&run_dir, checkout.as_ref())?;
        Ok(Self {
            policy,
            injector,
            policy_input: request.policy.clone(),
            policy_seen,
            env: source.env,
            image,
            save,
            display: if request.headless {
                Display::Headless
            } else {
                Display::Window
            },
            clipboard: request.clipboard,
            keep_vm: request.keep_vm,
            vm,
            volumes: request.volumes.clone(),
            disks,
            data_dir,
            run_dir,
            run_id,
            requests,
        })
    }

    pub(super) fn status_path(&self) -> PathBuf {
        self.run_dir.join("ready.jsonl")
    }

    pub(super) fn recording(&self) -> Recording {
        Recording {
            db_path: request_log::db_path(&self.data_dir),
            run_id: self.run_id.clone(),
        }
    }
}

/// The image to clone: `--image`, else the config's `[run] image`, else the default. A policy file
/// has no config to read.
pub(super) fn resolve_image(request: &RunRequest) -> Result<String, RunError> {
    if let Some(image) = &request.image {
        return Ok(image.clone());
    }
    let configured = match &request.policy {
        Input::Config(path) => Config::load(path)
            .map_err(RunError::Config)?
            .run_image()
            .map(str::to_owned),
        Input::File(_) => None,
    };
    Ok(configured.unwrap_or_else(|| doctor::DEFAULT_IMAGE.to_owned()))
}

/// Reads the secrets once, so that a missing one stops the run. A policy without inject rules
/// gets one too: a reload may add some.
async fn injector(
    injections: &[Injection],
    policy: &CompiledPolicy,
    variables: &Variables<'_>,
) -> Result<Arc<Injector>, RunError> {
    let injector = Injector::prepare(injections, &policy.inject, variables).await?;
    Ok(Arc::new(injector))
}

/// Off the async threads, so that a slow fetch can still be interrupted.
pub(super) async fn load_policy(
    input: &Input,
    refresh: Refresh,
    data_dir: &Path,
) -> Result<Loaded, RunError> {
    let input = input.clone();
    let data_dir = data_dir.to_owned();
    task::spawn_blocking(move || match input {
        Input::File(path) => {
            policy::load_extended(&path, Some(&data_dir), refresh).map_err(RunError::Policy)
        }
        Input::Config(path) => load_config_policy(&path, &data_dir, refresh),
    })
    .await
    .map_err(|error| RunError::Start(io::Error::other(error)))?
}

/// The policy of a config, with what its `extends` brings.
fn load_config_policy(path: &Path, data_dir: &Path, refresh: Refresh) -> Result<Loaded, RunError> {
    let config = Config::load(path).map_err(RunError::Config)?;
    let base = config
        .checkout(Some(data_dir), refresh, None)
        .map_err(RunError::Config)?;
    let loaded = config
        .policy(base.as_ref(), Some(data_dir), refresh)
        .map_err(RunError::Policy)?;
    loaded.ok_or_else(|| {
        RunError::Config(ConfigError::NoSection {
            path: path.to_owned(),
            name: "policy",
        })
    })
}

/// Keeps which commit of a repository the run used.
fn record(run_dir: &Path, checkout: Option<&Checkout>) -> Result<(), RunError> {
    let Some(checkout) = checkout else {
        return Ok(());
    };
    let line = format!("{}\n", checkout.full_name());
    fs::write(run_dir.join("extends.txt"), line).map_err(RunError::Start)
}

/// The run's folder is named for its VM.
/// The VM name without its prefix.
fn run_id(vm: &ThrowawayName) -> String {
    vm.name()
        .as_str()
        .trim_start_matches(THROWAWAY_PREFIX)
        .to_owned()
}

fn create_run_dir(data_dir: &Path, id: &str) -> Result<PathBuf, RunError> {
    data_dir::new_log_dir(data_dir, id).map_err(RunError::Start)
}

fn handle_leftovers(vms: &Vms, remove: bool) -> Result<(), RunError> {
    for leftover in vms.leftovers()? {
        let name = leftover.name().as_str();
        if remove {
            vms.remove(&leftover)?;
            eprintln!("sour: removed {name}, left over from an earlier run");
        } else {
            eprintln!(
                "sour: {name} is left over from an earlier run; remove it with \
                 `tart delete {name}` or `--remove-leftovers`"
            );
        }
    }
    Ok(())
}
