use smoltcp::phy::ChecksumCapabilities;
use smoltcp::wire::{
    EthernetAddress, EthernetFrame, EthernetProtocol, EthernetRepr, IpProtocol, Ipv4Packet,
    Ipv4Repr, TcpControl, TcpPacket, TcpRepr, TcpSeqNumber,
};

use super::*;
use crate::feature::network::{GUEST, PROXY_PORT};

fn syn(source_port: u16) -> Vec<u8> {
    let tcp = TcpRepr {
        src_port: source_port,
        dst_port: PROXY_PORT,
        control: TcpControl::Syn,
        seq_number: TcpSeqNumber(1),
        ack_number: None,
        window_len: 4096,
        window_scale: None,
        max_seg_size: None,
        sack_permitted: false,
        sack_ranges: [None; 3],
        timestamp: None,
        payload: &[],
    };
    let ip = Ipv4Repr {
        src_addr: GUEST,
        dst_addr: PROXY,
        next_header: IpProtocol::Tcp,
        payload_len: tcp.buffer_len(),
        hop_limit: 64,
    };
    let ethernet = EthernetRepr {
        src_addr: EthernetAddress([2, 0, 0, 0, 0, 2]),
        dst_addr: GATEWAY_MAC,
        ethertype: EthernetProtocol::Ipv4,
    };
    let mut buffer = vec![0; ethernet.buffer_len() + ip.buffer_len() + ip.payload_len];
    let checksums = ChecksumCapabilities::default();
    let mut frame = EthernetFrame::new_unchecked(&mut buffer[..]);
    ethernet.emit(&mut frame);
    let mut packet = Ipv4Packet::new_unchecked(frame.payload_mut());
    ip.emit(&mut packet, &checksums);
    tcp.emit(
        &mut TcpPacket::new_unchecked(packet.payload_mut()),
        &ip.src_addr.into(),
        &ip.dst_addr.into(),
        &checksums,
    );
    buffer
}

fn stack(connections: usize) -> Stack {
    let proxy = "127.0.0.1:1".parse().unwrap();
    Stack::new(proxy, Arc::default(), connections * connection::MEMORY)
}

#[test]
fn memory_bounds_the_number_of_connections() {
    let mut stack = stack(2);
    for port in 50000..50005 {
        stack.ingest(&syn(port));
    }
    assert_eq!(stack.connection_count(), 2);
}

#[test]
fn a_repeated_first_segment_opens_nothing_new() {
    let mut stack = stack(8);
    stack.ingest(&syn(50000));
    stack.ingest(&syn(50000));
    assert_eq!(stack.connection_count(), 1);
}

#[test]
fn a_dropped_frame_reaches_nothing() {
    let mut stack = stack(8);
    let mut elsewhere = syn(50000);
    elsewhere[0] = 4;
    stack.ingest(&elsewhere);
    assert!(stack.queues.incoming.is_empty() && stack.queues.outgoing.is_empty());
    assert_eq!(stack.connection_count(), 0);
}
