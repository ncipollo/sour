//! Keeping what a run did: the stopped VM takes an image's name.
//!
//! Only a VM that the guest itself shut down is saved. `tart run` also succeeds when the host
//! stops the VM, such as when its window is closed, so its log is what tells them apart.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::feature::run::{RunError, SaveRequest};
use crate::feature::vm::{THROWAWAY_PREFIX, ThrowawayName, VmName, Vms};

/// What `tart run` prints when the guest shut down.
pub(super) const GUEST_STOPPED: &str = "guest has stopped the virtual machine";

/// Where the VM goes once the run is over.
pub(super) struct Save {
    source: VmName,
    target: VmName,
}

impl Save {
    pub(super) fn prepare(
        vms: &Vms,
        request: &SaveRequest,
        source: &VmName,
    ) -> Result<Self, RunError> {
        let target = match request {
            SaveRequest::Source => source.clone(),
            SaveRequest::New(name) => new_image(vms, name)?,
        };
        Ok(Self {
            source: source.clone(),
            target,
        })
    }

    pub(super) fn image(&self) -> &str {
        self.target.as_str()
    }

    /// Turns the stopped VM into the image. Returns the name of a replaced image that could not be
    /// deleted.
    pub(super) fn store(
        &self,
        vms: &Vms,
        vm: &ThrowawayName,
        data_dir: &Path,
    ) -> Result<Option<VmName>, RunError> {
        let is_new = self.target != self.source;
        // It may have appeared while the VM was running.
        if is_new && vms.exists(&self.target)? {
            return Err(RunError::ImageExists(self.target.as_str().to_owned()));
        }
        let replaced = vms.promote(vm, &self.target)?;
        if is_new && let Err(error) = self.copy_password(data_dir) {
            eprintln!("sour: cannot copy the image's password file: {error}");
        }
        Ok(replaced)
    }

    /// A new image has the source's account, so it needs the source's password.
    fn copy_password(&self, data_dir: &Path) -> std::io::Result<()> {
        let file = |name: &VmName| data_dir.join(format!("images/{}.password", name.as_str()));
        let (from, to) = (file(&self.source), file(&self.target));
        match fs::copy(from, &to) {
            // An image that was not built by `sour` has none, and a stale one would mislead.
            Err(error) if error.kind() == ErrorKind::NotFound => remove_if_there(to),
            result => result.map(drop),
        }
    }
}

fn remove_if_there(path: PathBuf) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// The names the build script accepts, and nothing that exists.
fn new_image(vms: &Vms, name: &str) -> Result<VmName, RunError> {
    let usable = name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b));
    if !usable || name.starts_with(THROWAWAY_PREFIX) {
        return Err(RunError::ImageName(name.to_owned()));
    }
    let image = VmName::new(name)?;
    if vms.exists(&image)? {
        return Err(RunError::ImageExists(name.to_owned()));
    }
    Ok(image)
}

/// Whether the log of `tart run` says the guest shut down.
pub(super) fn guest_shut_down(tart_log: &Path) -> bool {
    let log = fs::read(tart_log).unwrap_or_default();
    String::from_utf8_lossy(&log)
        .lines()
        .any(|line| line.trim() == GUEST_STOPPED)
}
