//! The whole of a VM's network.
//!
//! `tart run --net-fd` hands every ethernet frame from the guest to `sour`. It answers ARP and
//! DHCP, relays TCP from one guest-facing address to the proxy on loopback, and drops everything
//! else. There is no NAT, routing or forwarding; see `docs/lockdown.md`.

mod device;
mod dhcp;
mod engine;
mod filter;
mod link;
mod relay;
mod stack;

#[cfg(test)]
mod tests;

use std::error::Error;
use std::fmt;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::os::unix::net::UnixDatagram;

use smoltcp::wire::EthernetAddress;
use tokio::task::JoinHandle;

/// The address `sour` answers ARP for and hands out as the router.
pub const GATEWAY: Ipv4Addr = Ipv4Addr::new(192, 168, 127, 1);
/// The one address leased to the guest.
pub const GUEST: Ipv4Addr = Ipv4Addr::new(192, 168, 127, 2);
/// The proxy as the guest sees it. It must stay outside the guest's subnet, or macOS Local Network
/// Privacy blocks non-Apple programs in the guest.
pub const PROXY: Ipv4Addr = Ipv4Addr::new(198, 18, 0, 1);
pub const PROXY_PORT: u16 = 8080;
const PREFIX_LENGTH: u8 = 24;
/// Locally administered, and only ever seen by the one guest.
const GATEWAY_MAC: EthernetAddress = EthernetAddress([0x02, 0x73, 0x6f, 0x75, 0x72, 0x01]);
/// An ethernet header and 1500 bytes.
const MAX_FRAME: usize = 1514;

#[derive(Debug)]
pub enum NetworkError {
    NotLoopback(SocketAddr),
    Socket(io::Error),
}

impl fmt::Display for NetworkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotLoopback(address) => {
                write!(f, "the proxy must be on loopback, not {address}")
            }
            Self::Socket(error) => write!(f, "cannot create the virtual network: {error}"),
        }
    }
}

impl Error for NetworkError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::NotLoopback(_) => None,
            Self::Socket(error) => Some(error),
        }
    }
}

/// A running virtual network. Dropping it takes the guest's network away.
#[derive(Debug)]
pub struct VirtualNetwork {
    task: JoinHandle<io::Error>,
}

impl VirtualNetwork {
    /// Starts the network on the current tokio runtime, relaying to the proxy at `proxy`. Also
    /// returns the guest end of the link, for `tart run --net-fd`.
    pub fn start(proxy: SocketAddr) -> Result<(Self, UnixDatagram), NetworkError> {
        if !proxy.ip().is_loopback() {
            return Err(NetworkError::NotLoopback(proxy));
        }
        let (host, guest) = link::pair().map_err(NetworkError::Socket)?;
        let task = tokio::spawn(engine::run(host, proxy));
        Ok((Self { task }, guest))
    }

    /// Resolves if the network stops working, describing why. Safe to cancel and call again.
    pub async fn wait_failure(&mut self) -> String {
        match (&mut self.task).await {
            Ok(error) => error.to_string(),
            Err(error) => error.to_string(),
        }
    }
}

impl Drop for VirtualNetwork {
    fn drop(&mut self) {
        self.task.abort();
    }
}
