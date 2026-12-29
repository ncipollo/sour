use smoltcp::wire::Ipv4Address;

use super::*;
use crate::feature::network::filter::{self, Accepted};

const GUEST_MAC: EthernetAddress = EthernetAddress([2, 0, 0, 0, 0, 2]);

fn request(message_type: DhcpMessageType) -> DhcpRepr<'static> {
    let template = response(&empty(), DhcpMessageType::Nak);
    DhcpRepr {
        message_type,
        server_ip: Ipv4Address::UNSPECIFIED,
        server_identifier: None,
        ..template
    }
}

fn empty() -> DhcpRepr<'static> {
    DhcpRepr {
        message_type: DhcpMessageType::Discover,
        transaction_id: 7,
        secs: 0,
        client_hardware_address: GUEST_MAC,
        client_ip: Ipv4Address::UNSPECIFIED,
        your_ip: Ipv4Address::UNSPECIFIED,
        server_ip: Ipv4Address::UNSPECIFIED,
        router: None,
        subnet_mask: None,
        relay_agent_ip: Ipv4Address::UNSPECIFIED,
        broadcast: false,
        requested_ip: None,
        client_identifier: None,
        server_identifier: None,
        parameter_request_list: None,
        dns_servers: None,
        max_size: None,
        lease_duration: None,
        renew_duration: None,
        rebind_duration: None,
        additional_options: &[],
    }
}

/// The request as the guest would put it on the wire.
fn frame(dhcp: &DhcpRepr) -> Vec<u8> {
    let udp = UdpRepr {
        src_port: CLIENT_PORT,
        dst_port: SERVER_PORT,
    };
    let ip = Ipv4Repr {
        src_addr: Ipv4Address::UNSPECIFIED,
        dst_addr: Ipv4Address::BROADCAST,
        next_header: IpProtocol::Udp,
        payload_len: udp.header_len() + dhcp.buffer_len(),
        hop_limit: 64,
    };
    let ethernet = EthernetRepr {
        src_addr: GUEST_MAC,
        dst_addr: EthernetAddress::BROADCAST,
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
        |payload| dhcp.emit(&mut DhcpPacket::new_unchecked(payload)).unwrap(),
        &checksums,
    );
    buffer
}

fn answer(request: &DhcpRepr) -> Option<Vec<u8>> {
    let frame = frame(request);
    assert_eq!(filter::inspect(&frame), Some(Accepted::Dhcp));
    reply(&frame)
}

fn check(reply: &[u8], message_type: DhcpMessageType) {
    let ethernet = EthernetFrame::new_checked(reply).unwrap();
    assert_eq!(ethernet.dst_addr(), GUEST_MAC);
    let ip = Ipv4Packet::new_checked(ethernet.payload()).unwrap();
    let udp = UdpPacket::new_checked(ip.payload()).unwrap();
    assert_eq!((udp.src_port(), udp.dst_port()), (SERVER_PORT, CLIENT_PORT));
    let packet = DhcpPacket::new_checked(udp.payload()).unwrap();
    let dhcp = DhcpRepr::parse(&packet).unwrap();
    assert_eq!(dhcp.message_type, message_type);
    assert_eq!(dhcp.transaction_id, 7);
    assert_eq!(dhcp.server_identifier, Some(GATEWAY));
    assert_eq!(dhcp.your_ip, GUEST);
    assert_eq!(dhcp.router, Some(GATEWAY));
    assert_eq!(dhcp.subnet_mask, Some(Ipv4Address::new(255, 255, 255, 0)));
    assert_eq!(dhcp.lease_duration, Some(LEASE_SECONDS));
    assert_eq!(dhcp.dns_servers, None);
}

#[test]
fn offers_the_fixed_lease() {
    let offer = answer(&request(DhcpMessageType::Discover)).unwrap();
    check(&offer, DhcpMessageType::Offer);
}

#[test]
fn acknowledges_a_request_for_it() {
    let mut select = request(DhcpMessageType::Request);
    select.requested_ip = Some(GUEST);
    select.server_identifier = Some(GATEWAY);
    check(&answer(&select).unwrap(), DhcpMessageType::Ack);

    let mut renew = request(DhcpMessageType::Request);
    renew.client_ip = GUEST;
    check(&answer(&renew).unwrap(), DhcpMessageType::Ack);
}

#[test]
fn refuses_another_address_and_ignores_other_servers() {
    let mut wrong = request(DhcpMessageType::Request);
    wrong.requested_ip = Some(Ipv4Address::new(10, 0, 0, 5));
    assert_eq!(
        answer_type(&wrong),
        Some(DhcpMessageType::Nak),
        "a stale lease is refused"
    );
    let mut other = request(DhcpMessageType::Request);
    other.server_identifier = Some(Ipv4Address::new(10, 0, 0, 1));
    assert_eq!(answer(&other), None);
    assert_eq!(answer(&request(DhcpMessageType::Release)), None);
}

#[test]
fn garbage_gets_no_answer() {
    let frame = frame(&request(DhcpMessageType::Discover));
    for length in 0..frame.len() {
        reply(&frame[..length]);
    }
    assert_eq!(reply(&[0xff; 64]), None);
}
