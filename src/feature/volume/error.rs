use std::error::Error;
use std::fmt;
use std::io;

use crate::feature::command::CommandError;
use crate::feature::storage::StorageError;
use crate::feature::volume::VolumeName;

#[derive(Debug)]
pub enum VolumeError {
    Exists(VolumeName),
    Missing(VolumeName),
    InUse(VolumeName),
    /// One run asked for the same volume twice.
    Repeated(VolumeName),
    NotConfirmed(VolumeName),
    NoHome,
    Command(CommandError),
    Storage(StorageError),
    Io(io::Error),
}

impl fmt::Display for VolumeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exists(name) => write!(f, "the volume {name} already exists"),
            Self::Missing(name) => write!(
                f,
                "there is no volume {name}; create it with `sour volume create {name} --size <size>`"
            ),
            Self::InUse(name) => write!(f, "the volume {name} is in use"),
            Self::Repeated(name) => write!(f, "the volume {name} is listed twice"),
            Self::NotConfirmed(name) => write!(
                f,
                "the volume {name} was not deleted; pass --yes to delete it without being asked"
            ),
            Self::NoHome => write!(f, "no home directory; set HOME"),
            Self::Command(error) => error.fmt(f),
            Self::Storage(error) => error.fmt(f),
            Self::Io(error) => write!(f, "cannot manage the volume: {error}"),
        }
    }
}

impl Error for VolumeError {}

impl From<CommandError> for VolumeError {
    fn from(error: CommandError) -> Self {
        Self::Command(error)
    }
}

impl From<io::Error> for VolumeError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<StorageError> for VolumeError {
    fn from(error: StorageError) -> Self {
        Self::Storage(error)
    }
}
