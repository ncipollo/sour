//! Decides which frames from the guest may be looked at further.
//!
//! Every frame is untrusted. This runs before anything reaches the TCP/IP stack, accepts three
//! kinds of traffic and nothing else, and reads only through checked accessors.

use std::net::Ipv4Addr;

use crate::feature::network::{GATEWAY, GATEWAY_MAC, GUEST, MAX_FRAME, PROXY, PROXY_PORT};

const ETHERNET_HEADER: usize = 14;
const ETHERTYPE_IPV4: u16 = 0x0800;
const ETHERTYPE_ARP: u16 = 0x0806;
/// Version 4 with a header of five words, so no options.
const IPV4_WITHOUT_OPTIONS: u8 = 0x45;
const IPV4_HEADER: usize = 20;
/// The "more fragments" flag and the fragment offset.
const FRAGMENT_BITS: u16 = 0x3fff;
const PROTOCOL_TCP: u8 = 6;
const PROTOCOL_UDP: u8 = 17;
const TCP_HEADER: usize = 20;
const UDP_HEADER: usize = 8;
const DHCP_SERVER_PORT: u16 = 67;
const DHCP_CLIENT_PORT: u16 = 68;
const SYN: u8 = 0x02;
const ACK: u8 = 0x10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Accepted {
    /// ARP about the gateway's address.
    Arp,
    Dhcp,
    /// TCP to the proxy's address. `opening` marks the first segment of a connection.
    ProxyTcp {
        source_port: u16,
        opening: bool,
    },
}

/// Classifies a frame. `None` means drop it.
pub(super) fn inspect(frame: &[u8]) -> Option<Accepted> {
    if frame.len() > MAX_FRAME {
        return None;
    }
    let destination = frame.get(..6)?;
    if destination != GATEWAY_MAC.0 && destination != [0xff; 6] {
        return None;
    }
    let payload = frame.get(ETHERNET_HEADER..)?;
    match read_u16(frame, 12)? {
        ETHERTYPE_ARP => arp(payload),
        ETHERTYPE_IPV4 => ipv4(payload),
        _ => None,
    }
}

fn arp(packet: &[u8]) -> Option<Accepted> {
    // Ethernet hardware addresses (type 1, length 6) and IPv4 ones (length 4).
    let ethernet_ipv4 = packet.get(..6)? == [0, 1, 8, 0, 6, 4];
    let operation = read_u16(packet, 6)?;
    let target = read_address(packet, 24)?;
    (ethernet_ipv4 && matches!(operation, 1 | 2) && target == GATEWAY).then_some(Accepted::Arp)
}

/// Whether the header has no options and the packet is not a fragment.
fn is_plain(packet: &[u8]) -> Option<bool> {
    let fragment = read_u16(packet, 6)? & FRAGMENT_BITS != 0;
    Some(*packet.first()? == IPV4_WITHOUT_OPTIONS && !fragment)
}

fn ipv4(packet: &[u8]) -> Option<Accepted> {
    if !is_plain(packet)? {
        return None;
    }
    // Shorter than the frame is fine: ethernet pads small packets.
    let length = usize::from(read_u16(packet, 2)?);
    let payload = packet.get(IPV4_HEADER..length)?;
    let source = read_address(packet, 12)?;
    let destination = read_address(packet, 16)?;
    match *packet.get(9)? {
        PROTOCOL_TCP if source == GUEST && destination == PROXY => tcp(payload),
        PROTOCOL_UDP if is_dhcp_path(source, destination) => dhcp(payload),
        _ => None,
    }
}

fn is_dhcp_path(source: Ipv4Addr, destination: Ipv4Addr) -> bool {
    (source == Ipv4Addr::UNSPECIFIED || source == GUEST)
        && (destination == Ipv4Addr::BROADCAST || destination == GATEWAY)
}

fn tcp(segment: &[u8]) -> Option<Accepted> {
    if segment.len() < TCP_HEADER || read_u16(segment, 2)? != PROXY_PORT {
        return None;
    }
    Some(Accepted::ProxyTcp {
        source_port: read_u16(segment, 0)?,
        opening: segment.get(13)? & (SYN | ACK) == SYN,
    })
}

fn dhcp(datagram: &[u8]) -> Option<Accepted> {
    let ports = (read_u16(datagram, 0)?, read_u16(datagram, 2)?);
    let length = usize::from(read_u16(datagram, 4)?);
    let complete = length >= UDP_HEADER && length <= datagram.len();
    (complete && ports == (DHCP_CLIENT_PORT, DHCP_SERVER_PORT)).then_some(Accepted::Dhcp)
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    let field = bytes.get(at..at + 2)?;
    Some(u16::from_be_bytes(field.try_into().ok()?))
}

fn read_address(bytes: &[u8], at: usize) -> Option<Ipv4Addr> {
    let field: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
    Some(Ipv4Addr::from(field))
}

#[cfg(test)]
mod tests;
