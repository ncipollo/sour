//! Named disk images that outlive runs. A run attaches them to its VM with `tart run --disk`.
//!
//! What is on a volume is written by the guest, so nothing here reads or mounts it.

mod error;
mod lock;
mod name;
mod size;
mod store;

use std::io::{self, IsTerminal};

use crate::feature::command::SystemRunner;
use crate::feature::data_dir::data_dir;
use crate::feature::prompt;
use crate::feature::storage;

pub use error::VolumeError;
pub use name::{InvalidVolume, VolumeMount, VolumeName};
pub use size::Size;
pub use store::{VolumeInfo, Volumes};

pub fn create(name: &VolumeName, size: Size) -> Result<(), VolumeError> {
    host_volumes()?.create(name, size)
}

pub fn list() -> Result<Vec<VolumeInfo>, VolumeError> {
    host_volumes()?.list()
}

/// Deletes a volume and its data. Without `assume_yes` it asks, which needs a terminal.
pub fn delete(name: &VolumeName, assume_yes: bool) -> Result<(), VolumeError> {
    host_volumes()?.delete(name, || {
        if assume_yes {
            return Ok(true);
        }
        let stdin = io::stdin();
        if !stdin.is_terminal() {
            return Ok(false);
        }
        let question = format!("Delete the volume {name} and all of its data?");
        prompt::confirms(&question, &mut stdin.lock(), &mut io::stdout())
    })
}

fn host_volumes() -> Result<Volumes<'static>, VolumeError> {
    let data_dir = data_dir().ok_or(VolumeError::NoHome)?;
    Ok(Volumes::new(
        &SystemRunner,
        storage::volumes_dir(&data_dir)?,
    ))
}
