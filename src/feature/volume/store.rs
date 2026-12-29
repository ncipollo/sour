//! The images in `<data dir>/volumes`.

#[cfg(test)]
mod tests;

use std::fs::{self, DirBuilder, File};
use std::io::{self, ErrorKind};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use crate::feature::command::CommandRunner;
use crate::feature::vm::Disk;
use crate::feature::volume::{Size, VolumeError, VolumeMount, VolumeName, lock};

const EXTENSION: &str = "asif";

#[derive(Debug, PartialEq, Eq)]
pub struct VolumeInfo {
    pub name: VolumeName,
    /// The size asked for when the volume was made.
    pub size: Option<Size>,
    /// What the image takes up on the host.
    pub used: u64,
    pub in_use: bool,
}

pub struct Volumes<'a> {
    runner: &'a dyn CommandRunner,
    dir: PathBuf,
}

impl<'a> Volumes<'a> {
    pub fn new(runner: &'a dyn CommandRunner, data_dir: &Path) -> Self {
        Self {
            runner,
            dir: data_dir.join("volumes"),
        }
    }

    pub fn create(&self, name: &VolumeName, size: Size) -> Result<(), VolumeError> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        let _lock = lock::acquire(&self.dir, name)?;
        let image = self.image(name);
        if image.try_exists()? {
            return Err(VolumeError::Exists(name.clone()));
        }
        let created = self.format(name, size, &image);
        if created.is_err() {
            // What went wrong matters more than whether there was anything to remove.
            let _ = fs::remove_file(&image);
        }
        created
    }

    fn format(&self, name: &VolumeName, size: Size, image: &Path) -> Result<(), VolumeError> {
        let bytes = size.bytes().to_string();
        let path = image.to_string_lossy();
        let args = [
            "image",
            "create",
            "blank",
            "--format",
            "ASIF",
            "--fs",
            "APFS",
            "--volumeName",
            name.as_str(),
            "--size",
            &bytes,
            &path,
        ];
        self.runner.stdout("diskutil", &args)?;
        // Kept on the side, so that listing never has to look inside an image.
        fs::write(self.size_file(name), bytes)?;
        Ok(())
    }

    /// Every volume, by name.
    pub fn list(&self) -> Result<Vec<VolumeInfo>, VolumeError> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut volumes = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if let Some(name) = volume_name(&path) {
                volumes.push(self.info(name, &path)?);
            }
        }
        volumes.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(volumes)
    }

    fn info(&self, name: VolumeName, image: &Path) -> Result<VolumeInfo, VolumeError> {
        let in_use = match lock::acquire(&self.dir, &name) {
            Ok(_) => false,
            Err(VolumeError::InUse(_)) => true,
            Err(error) => return Err(error),
        };
        let size = fs::read_to_string(self.size_file(&name))
            .ok()
            .and_then(|bytes| Size::from_bytes(bytes.trim().parse().ok()?));
        Ok(VolumeInfo {
            used: fs::metadata(image)?.blocks() * 512,
            name,
            size,
            in_use,
        })
    }

    /// Deletes a volume that nothing is using, if `confirm` agrees.
    pub fn delete(
        &self,
        name: &VolumeName,
        confirm: impl FnOnce() -> io::Result<bool>,
    ) -> Result<(), VolumeError> {
        let _lock = self.lock_existing(name)?;
        if !confirm()? {
            return Err(VolumeError::NotConfirmed(name.clone()));
        }
        fs::remove_file(self.image(name))?;
        match fs::remove_file(self.size_file(name)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    /// Locks each volume and returns what a VM needs to attach it.
    pub fn open(&self, mounts: &[VolumeMount]) -> Result<Vec<Disk>, VolumeError> {
        let mut disks = Vec::with_capacity(mounts.len());
        for (index, mount) in mounts.iter().enumerate() {
            if mounts[..index].iter().any(|seen| seen.name == mount.name) {
                return Err(VolumeError::Repeated(mount.name.clone()));
            }
            disks.push(Disk {
                lock: self.lock_existing(&mount.name)?,
                path: self.image(&mount.name),
                read_only: mount.read_only,
            });
        }
        Ok(disks)
    }

    fn lock_existing(&self, name: &VolumeName) -> Result<File, VolumeError> {
        let image = self.image(name);
        let missing = || VolumeError::Missing(name.clone());
        // Checked first, so that a mistyped name leaves no lock file behind.
        if !image.try_exists()? {
            return Err(missing());
        }
        let lock = lock::acquire(&self.dir, name)?;
        // It may have been deleted before the lock was taken.
        if !image.try_exists()? {
            return Err(missing());
        }
        Ok(lock)
    }

    fn image(&self, name: &VolumeName) -> PathBuf {
        self.dir.join(format!("{name}.{EXTENSION}"))
    }

    fn size_file(&self, name: &VolumeName) -> PathBuf {
        self.dir.join(format!("{name}.size"))
    }
}

/// The volume an image file belongs to.
fn volume_name(path: &Path) -> Option<VolumeName> {
    if path.extension()? != EXTENSION {
        return None;
    }
    path.file_stem()?.to_str()?.parse().ok()
}
