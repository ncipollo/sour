use std::net::Ipv4Addr;

use super::*;

const GUEST_MAC: [u8; 6] = [2, 0, 0, 0, 0, 2];
const OTHER: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);

fn ethernet(ethertype: u16, payload: &[u8]) -> Vec<u8> {
    let mut frame = GATEWAY_MAC.0.to_vec();
    frame.extend(GUEST_MAC);
    frame.extend(ethertype.to_be_bytes());
    frame.extend(payload);
    frame
}

fn arp_frame(operation: u16, target: Ipv4Addr) -> Vec<u8> {
    let mut packet = vec![0, 1, 8, 0, 6, 4];
    packet.extend(operation.to_be_bytes());
    packet.extend(GUEST_MAC);
    packet.extend(GUEST.octets());
    packet.extend([0; 6]);
    packet.extend(target.octets());
    ethernet(ETHERTYPE_ARP, &packet)
}

fn ip_frame(protocol: u8, source: Ipv4Addr, destination: Ipv4Addr, payload: &[u8]) -> Vec<u8> {
    let length = u16::try_from(IPV4_HEADER + payload.len()).unwrap();
    let mut packet = vec![IPV4_WITHOUT_OPTIONS, 0];
    packet.extend(length.to_be_bytes());
    // Identification, "don't fragment", time to live, protocol and checksum.
    packet.extend([0, 0, 0x40, 0, 64, protocol, 0, 0]);
    packet.extend(source.octets());
    packet.extend(destination.octets());
    packet.extend(payload);
    ethernet(ETHERTYPE_IPV4, &packet)
}

fn segment(port: u16, flags: u8) -> Vec<u8> {
    let mut segment = vec![0; TCP_HEADER];
    segment[..2].copy_from_slice(&50000_u16.to_be_bytes());
    segment[2..4].copy_from_slice(&port.to_be_bytes());
    segment[13] = flags;
    segment
}

fn datagram(source: u16, destination: u16) -> Vec<u8> {
    let mut datagram = Vec::new();
    for field in [source, destination, 8, 0] {
        datagram.extend(field.to_be_bytes());
    }
    datagram
}

fn tcp_to_proxy(flags: u8) -> Vec<u8> {
    ip_frame(PROTOCOL_TCP, GUEST, PROXY, &segment(PROXY_PORT, flags))
}

fn proxy_tcp(opening: bool) -> Option<Accepted> {
    Some(Accepted::ProxyTcp {
        source_port: 50000,
        opening,
    })
}

#[test]
fn accepts_arp_for_the_gateway() {
    assert_eq!(inspect(&arp_frame(1, GATEWAY)), Some(Accepted::Arp));
    assert_eq!(inspect(&arp_frame(2, GATEWAY)), Some(Accepted::Arp));
    let mut broadcast = arp_frame(1, GATEWAY);
    broadcast[..6].fill(0xff);
    assert_eq!(inspect(&broadcast), Some(Accepted::Arp));
}

#[test]
fn accepts_dhcp() {
    let discover = ip_frame(
        PROTOCOL_UDP,
        Ipv4Addr::UNSPECIFIED,
        Ipv4Addr::BROADCAST,
        &datagram(68, 67),
    );
    assert_eq!(inspect(&discover), Some(Accepted::Dhcp));
    let renewal = ip_frame(PROTOCOL_UDP, GUEST, GATEWAY, &datagram(68, 67));
    assert_eq!(inspect(&renewal), Some(Accepted::Dhcp));
}

#[test]
fn accepts_tcp_to_the_proxy_and_marks_openings() {
    assert_eq!(inspect(&tcp_to_proxy(SYN)), proxy_tcp(true));
    assert_eq!(inspect(&tcp_to_proxy(SYN | ACK)), proxy_tcp(false));
    assert_eq!(inspect(&tcp_to_proxy(ACK)), proxy_tcp(false));
    let mut padded = tcp_to_proxy(ACK);
    padded.extend([0; 6]);
    assert_eq!(inspect(&padded), proxy_tcp(false));
}

#[test]
fn drops_other_arp() {
    assert_eq!(inspect(&arp_frame(1, GUEST)), None);
    assert_eq!(inspect(&arp_frame(1, OTHER)), None);
    assert_eq!(inspect(&arp_frame(3, GATEWAY)), None);
}

#[test]
fn drops_other_tcp_destinations() {
    let syn = segment(PROXY_PORT, SYN);
    for (source, destination) in [(GUEST, OTHER), (GUEST, GATEWAY), (OTHER, PROXY)] {
        let frame = ip_frame(PROTOCOL_TCP, source, destination, &syn);
        assert_eq!(inspect(&frame), None, "{source} -> {destination}");
    }
    for port in [22, 53, 80, 443, 8081] {
        let frame = ip_frame(PROTOCOL_TCP, GUEST, PROXY, &segment(port, SYN));
        assert_eq!(inspect(&frame), None, "port {port}");
    }
}

#[test]
fn drops_other_udp_icmp_and_protocols() {
    let dns = ip_frame(PROTOCOL_UDP, GUEST, GATEWAY, &datagram(5000, 53));
    let quic = ip_frame(PROTOCOL_UDP, GUEST, PROXY, &datagram(68, 67));
    let remote_dhcp = ip_frame(PROTOCOL_UDP, GUEST, OTHER, &datagram(68, 67));
    let echo = [8, 0, 0, 0, 0, 0, 0, 0];
    let ping = ip_frame(1, GUEST, GATEWAY, &echo);
    let ping_proxy = ip_frame(1, GUEST, PROXY, &echo);
    for frame in [dns, quic, remote_dhcp, ping, ping_proxy] {
        assert_eq!(inspect(&frame), None, "{frame:?}");
    }
}

#[test]
fn drops_ipv6_and_other_ethertypes() {
    let mut ipv6 = vec![0x60; 40];
    ipv6[6] = PROTOCOL_TCP;
    assert_eq!(inspect(&ethernet(0x86dd, &ipv6)), None);
    // A VLAN tag does not smuggle an accepted frame through.
    let mut tagged = vec![0, 1, 8, 0];
    tagged.extend(&tcp_to_proxy(SYN)[ETHERNET_HEADER..]);
    assert_eq!(inspect(&ethernet(0x8100, &tagged)), None);
}

#[test]
fn drops_options_and_fragments() {
    let mut options = tcp_to_proxy(SYN);
    options[ETHERNET_HEADER] = 0x46;
    assert_eq!(inspect(&options), None);
    for fragment in [[0x20, 0], [0x00, 1]] {
        let mut frame = tcp_to_proxy(SYN);
        frame[ETHERNET_HEADER + 6..ETHERNET_HEADER + 8].copy_from_slice(&fragment);
        assert_eq!(inspect(&frame), None, "{fragment:?}");
    }
}

#[test]
fn drops_frames_for_other_hardware_and_oversized_ones() {
    let mut elsewhere = tcp_to_proxy(SYN);
    elsewhere[0] = 0x04;
    assert_eq!(inspect(&elsewhere), None);
    let mut oversized = tcp_to_proxy(SYN);
    oversized.resize(MAX_FRAME + 1, 0);
    assert_eq!(inspect(&oversized), None);
}

#[test]
fn truncated_frames_are_dropped_without_panicking() {
    let frames = [
        arp_frame(1, GATEWAY),
        tcp_to_proxy(SYN),
        ip_frame(PROTOCOL_UDP, GUEST, GATEWAY, &datagram(68, 67)),
    ];
    for frame in frames {
        for length in 0..frame.len() {
            assert_eq!(inspect(&frame[..length]), None, "{length} of {frame:?}");
        }
    }
}

#[test]
fn no_single_corrupted_byte_panics() {
    let frame = tcp_to_proxy(SYN);
    for index in 0..frame.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut corrupted = frame.clone();
            corrupted[index] = value;
            inspect(&corrupted);
        }
    }
}
