//! Everything settled before anything is created: checks, leftovers, policy and names.

use std::collections::BTreeMap;
use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::feature::doctor::{self, Context};
use crate::feature::policy::{self, CompiledPolicy};
use crate::feature::run::save::Save;
use crate::feature::run::{Env, RunError, RunRequest};
use crate::feature::secrets::{self, Secret};
use crate::feature::storage;
use crate::feature::vm::{Disk, Display, THROWAWAY_PREFIX, ThrowawayName, VmName, Vms};
use crate::feature::volume::{VolumeMount, Volumes};

pub(super) struct Plan {
    pub policy: CompiledPolicy,
    /// One value for each of the policy's inject rules.
    pub injected: Vec<Secret>,
    /// The policy's `[env]` table.
    pub env: BTreeMap<String, String>,
    pub image: VmName,
    pub volumes: Vec<VolumeMount>,
    /// The volumes' images, locked for as long as the plan lives.
    pub disks: Vec<Disk>,
    pub vm: ThrowawayName,
    pub display: Display,
    pub keep_vm: bool,
    pub save: Option<Save>,
    pub data_dir: PathBuf,
    /// Holds this run's logs. It outlives the VM.
    pub run_dir: PathBuf,
}

impl Plan {
    pub(super) async fn prepare<P, M>(
        env: &Env<'_, P, M>,
        request: &RunRequest,
    ) -> Result<Self, RunError> {
        doctor::require_for_run(&Context {
            runner: env.runner,
            platform: env.platform.clone(),
            data_dir: env.data_dir.clone(),
            image: request.image.clone(),
        })?;
        let data_dir = env.data_dir.clone().ok_or(RunError::NoHome)?;
        handle_leftovers(&Vms::new(env.runner), request.remove_leftovers)?;
        let image = VmName::new(&request.image)?;
        let save = request.save.as_ref();
        let save = save
            .map(|to| Save::prepare(&Vms::new(env.runner), to, &image))
            .transpose()?;
        let source = policy::load(&request.policy)?;
        let policy = policy::compile(&source)?;
        // Like the secrets, before anything is created.
        let volumes = storage::volumes_dir(&data_dir)?;
        let disks = Volumes::new(env.runner, volumes).open(&request.volumes)?;
        // Before anything is created, so that a missing secret leaves nothing behind.
        let injected = secrets::resolve(&source.inject, env.variables).await?;
        let vm = ThrowawayName::generate();
        let run_dir = create_run_dir(&data_dir, &vm)?;
        Ok(Self {
            policy,
            injected,
            env: source.env,
            image,
            save,
            display: if request.headless {
                Display::Headless
            } else {
                Display::Window
            },
            keep_vm: request.keep_vm,
            vm,
            volumes: request.volumes.clone(),
            disks,
            data_dir,
            run_dir,
        })
    }

    pub(super) fn log_path(&self) -> PathBuf {
        self.run_dir.join("requests.jsonl")
    }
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

/// `runs/<UTC time>-<run id>`, readable only by the user.
fn create_run_dir(data_dir: &Path, vm: &ThrowawayName) -> Result<PathBuf, RunError> {
    let id = vm.name().as_str().trim_start_matches(THROWAWAY_PREFIX);
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let run_dir = data_dir
        .join("runs")
        .join(format!("{}-{id}", timestamp(seconds)));
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&run_dir)
        .map_err(RunError::Start)?;
    Ok(run_dir)
}

/// `YYYYMMDD-HHMMSS` in UTC.
fn timestamp(seconds: u64) -> String {
    let time = libc::time_t::try_from(seconds).unwrap_or_default();
    // SAFETY: `tm` is plain data, for which all zeroes is a valid value.
    let mut parts: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are valid for the duration of the call.
    unsafe { libc::gmtime_r(&time, &mut parts) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        parts.tm_year + 1900,
        parts.tm_mon + 1,
        parts.tm_mday,
        parts.tm_hour,
        parts.tm_min,
        parts.tm_sec
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_are_utc_and_sortable() {
        assert_eq!(timestamp(0), "19700101-000000");
        assert_eq!(timestamp(1_700_000_000), "20231114-221320");
    }
}
