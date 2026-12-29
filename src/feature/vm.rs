//! Throwaway VMs, run by the user-installed `tart` binary.
//!
//! A VM can only be started with its network connected to a socket that `sour` owns; see
//! `docs/lockdown.md`.

mod lifecycle;
mod name;
mod run_args;
pub mod tart;

pub use lifecycle::Vms;
pub use name::{InvalidVmName, THROWAWAY_PREFIX, ThrowawayName, VmName};
pub use run_args::{Disk, Display, RunOptions};
