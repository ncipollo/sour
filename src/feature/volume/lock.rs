//! One user of a volume at a time: two VMs writing to one image would corrupt it.

use std::fs::{File, TryLockError};
use std::path::Path;

use crate::feature::volume::{VolumeError, VolumeName};

/// Takes the lock beside the image, which lasts as long as any descriptor for the returned file is
/// open, in this process or one that inherited it. The image itself is left for the hypervisor to
/// lock. The empty file stays behind: removing it would race.
pub(super) fn acquire(dir: &Path, name: &VolumeName) -> Result<File, VolumeError> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(format!("{name}.lock")))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(VolumeError::InUse(name.clone())),
        Err(TryLockError::Error(error)) => Err(error.into()),
    }
}
