//! Boots the VM being provisioned.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;

use tokio::runtime::Runtime;
use tokio::task;

use crate::feature::command::SystemRunner;
use crate::feature::image::ImageError;
use crate::feature::network::VirtualNetwork;
use crate::feature::vm::tart::TART;
use crate::feature::vm::{Display, RunOptions, VmName, Vms};

/// Nothing listens here. Provisioning runs through the guest agent and needs no network, but the
/// VM still has to be on the virtual one: without it `tart` would give it unrestricted NAT.
const NO_PROXY: (Ipv4Addr, u16) = (Ipv4Addr::LOCALHOST, 1);

/// Runs a VM, headless and with no way out, until it shuts down.
pub fn boot(name: &str) -> Result<(), ImageError> {
    let name = VmName::new(name)?;
    let runtime = Runtime::new().map_err(ImageError::Start)?;
    runtime.block_on(run(name))
}

async fn run(name: VmName) -> Result<(), ImageError> {
    let (mut network, link) = VirtualNetwork::start(SocketAddr::from(NO_PROXY))?;
    let mut options = RunOptions::new(name.clone(), link);
    options.display = Display::Headless;
    let (mut child, guard) = options.spawn(Path::new(TART)).map_err(ImageError::Start)?;
    let mut exit = task::spawn_blocking(move || {
        let status = child.wait();
        guard.release();
        status
    });
    tokio::select! {
        status = &mut exit => match status {
            Ok(Ok(status)) if status.success() => Ok(()),
            Ok(Ok(status)) => Err(ImageError::Vm(status.to_string())),
            Ok(Err(error)) => Err(ImageError::Vm(error.to_string())),
            Err(error) => Err(ImageError::Vm(error.to_string())),
        },
        reason = network.wait_failure() => {
            // Best effort: the runtime waits for `tart run` to end before returning.
            let _ = Vms::new(&SystemRunner).stop(&name);
            Err(ImageError::Vm(reason))
        }
    }
}
