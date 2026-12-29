//! A DHCP server with one lease and no DNS server.

use smoltcp::phy::ChecksumCapabilities;
use smoltcp::wire::{
    DhcpMessageType, DhcpPacket, DhcpRepr, EthernetAddress, EthernetFrame, EthernetProtocol,
    EthernetRepr, IpAddress, IpProtocol, Ipv4Address, Ipv4Packet, Ipv4Repr, UdpPacket, UdpRepr,
};

use crate::feature::network::{GATEWAY, GATEWAY_MAC, GUEST, PREFIX_LENGTH};

const SERVER_PORT: u16 = 67;
const CLIENT_PORT: u16 = 68;
const LEASE_SECONDS: u32 = 24 * 60 * 60;

/// The frame answering a DHCP request, if it calls for one.
pub(super) fn reply(frame: &[u8]) -> Option<Vec<u8>> {
    let ethernet = EthernetFrame::new_checked(frame).ok()?;
    let ip = Ipv4Packet::new_checked(ethernet.payload()).ok()?;
    let udp = UdpPacket::new_checked(ip.payload()).ok()?;
    let packet = DhcpPacket::new_checked(udp.payload()).ok()?;
    let request = DhcpRepr::parse(&packet).ok()?;
    let message_type = answer_type(&request)?;
    Some(build(&request, message_type))
}

fn answer_type(request: &DhcpRepr) -> Option<DhcpMessageType> {
    match request.message_type {
        DhcpMessageType::Discover => Some(DhcpMessageType::Offer),
        DhcpMessageType::Request => {
            // The guest chose another server's offer.
            if request.server_identifier.is_some_and(|id| id != GATEWAY) {
                return None;
            }
            let wanted = request.requested_ip.unwrap_or(request.client_ip);
            Some(if wanted == GUEST {
                DhcpMessageType::Ack
            } else {
                DhcpMessageType::Nak
            })
        }
        _ => None,
    }
}

fn response<'a>(request: &DhcpRepr, message_type: DhcpMessageType) -> DhcpRepr<'a> {
    let granted = message_type != DhcpMessageType::Nak;
    let mask = Ipv4Address::from(u32::MAX << (32 - u32::from(PREFIX_LENGTH)));
    DhcpRepr {
        message_type,
        transaction_id: request.transaction_id,
        secs: 0,
        client_hardware_address: request.client_hardware_address,
        client_ip: Ipv4Address::UNSPECIFIED,
        your_ip: if granted {
            GUEST
        } else {
            Ipv4Address::UNSPECIFIED
        },
        server_ip: GATEWAY,
        router: granted.then_some(GATEWAY),
        subnet_mask: granted.then_some(mask),
        relay_agent_ip: Ipv4Address::UNSPECIFIED,
        broadcast: request.broadcast,
        requested_ip: None,
        client_identifier: None,
        server_identifier: Some(GATEWAY),
        parameter_request_list: None,
        dns_servers: None,
        max_size: None,
        lease_duration: granted.then_some(LEASE_SECONDS),
        renew_duration: None,
        rebind_duration: None,
        additional_options: &[],
    }
}

fn build(request: &DhcpRepr, message_type: DhcpMessageType) -> Vec<u8> {
    let dhcp = response(request, message_type);
    let udp = UdpRepr {
        src_port: SERVER_PORT,
        dst_port: CLIENT_PORT,
    };
    // The guest has no address yet, so the reply is broadcast at the IP layer and addressed to the
    // guest's hardware.
    let ip = Ipv4Repr {
        src_addr: GATEWAY,
        dst_addr: Ipv4Address::BROADCAST,
        next_header: IpProtocol::Udp,
        payload_len: udp.header_len() + dhcp.buffer_len(),
        hop_limit: 64,
    };
    let ethernet = EthernetRepr {
        src_addr: GATEWAY_MAC,
        dst_addr: destination(request),
        ethertype: EthernetProtocol::Ipv4,
    };
    let mut buffer = vec![0; ethernet.buffer_len() + ip.buffer_len() + ip.payload_len];
    let checksums = ChecksumCapabilities::default();
    let mut frame = EthernetFrame::new_unchecked(&mut buffer[..]);
    ethernet.emit(&mut frame);
    let mut packet = Ipv4Packet::new_unchecked(frame.payload_mut());
    ip.emit(&mut packet, &checksums);
    udp.emit(
        &mut UdpPacket::new_unchecked(packet.payload_mut()),
        &IpAddress::Ipv4(ip.src_addr),
        &IpAddress::Ipv4(ip.dst_addr),
        dhcp.buffer_len(),
        |payload| {
            // Cannot fail: the buffer was sized from the same representation.
            let _ = dhcp.emit(&mut DhcpPacket::new_unchecked(payload));
        },
        &checksums,
    );
    buffer
}

fn destination(request: &DhcpRepr) -> EthernetAddress {
    if request.broadcast {
        EthernetAddress::BROADCAST
    } else {
        request.client_hardware_address
    }
}

#[cfg(test)]
mod tests;
