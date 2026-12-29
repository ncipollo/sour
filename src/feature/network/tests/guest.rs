//! A minimal guest: a TCP/IP stack on the other end of the link.

use std::io::ErrorKind;
use std::os::unix::net::UnixDatagram;
use std::thread;
use std::time::Duration;

use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::socket::tcp::{Socket, SocketBuffer, State};
use smoltcp::time::Instant;
use smoltcp::wire::{EthernetAddress, HardwareAddress, IpCidr};

use crate::feature::network::device::FrameQueues;
use crate::feature::network::{GATEWAY, GUEST, MAX_FRAME, PREFIX_LENGTH, PROXY, PROXY_PORT};

const BUFFER: usize = 64 * 1024;

#[derive(Debug, Default)]
pub(super) struct Outcome {
    pub received: Vec<u8>,
    pub reset: bool,
}

struct Client {
    handle: SocketHandle,
    sent: usize,
    closed: bool,
    finished: bool,
    outcome: Outcome,
}

pub(super) struct Guest {
    link: UnixDatagram,
    queues: FrameQueues,
    interface: Interface,
    sockets: SocketSet<'static>,
}

impl Guest {
    pub(super) fn new(link: UnixDatagram) -> Self {
        link.set_nonblocking(true).unwrap();
        let mut queues = FrameQueues::default();
        let mac = EthernetAddress([2, 0, 0, 0, 0, 2]);
        let config = Config::new(HardwareAddress::Ethernet(mac));
        let mut interface = Interface::new(config, &mut queues, Instant::now());
        interface.update_ip_addrs(|addresses| {
            addresses
                .push(IpCidr::new(GUEST.into(), PREFIX_LENGTH))
                .unwrap();
        });
        interface
            .routes_mut()
            .add_default_ipv4_route(GATEWAY)
            .unwrap();
        Self {
            link,
            queues,
            interface,
            sockets: SocketSet::new(Vec::new()),
        }
    }

    /// Opens one connection per payload, all at once. Each sends its payload, closes its side and
    /// reads until the other side closes.
    pub(super) fn exchange(mut self, payloads: &[Vec<u8>]) -> Vec<Outcome> {
        let mut clients: Vec<Client> = (0..payloads.len()).map(|i| self.connect(i)).collect();
        while clients.iter().any(|client| !client.finished) {
            self.turn();
            for (client, payload) in clients.iter_mut().zip(payloads) {
                advance(self.sockets.get_mut(client.handle), client, payload);
            }
        }
        // Lets the final acknowledgements out.
        self.turn();
        clients.into_iter().map(|client| client.outcome).collect()
    }

    fn connect(&mut self, index: usize) -> Client {
        let mut socket = Socket::new(
            SocketBuffer::new(vec![0; BUFFER]),
            SocketBuffer::new(vec![0; BUFFER]),
        );
        let port = 49152 + u16::try_from(index).unwrap();
        socket
            .connect(self.interface.context(), (PROXY, PROXY_PORT), port)
            .unwrap();
        Client {
            handle: self.sockets.add(socket),
            sent: 0,
            closed: false,
            finished: false,
            outcome: Outcome::default(),
        }
    }

    fn turn(&mut self) {
        let mut buffer = [0; MAX_FRAME];
        while let Ok(length) = self.link.recv(&mut buffer) {
            self.queues.incoming.push_back(buffer[..length].to_vec());
        }
        self.interface
            .poll(Instant::now(), &mut self.queues, &mut self.sockets);
        while let Some(frame) = self.queues.outgoing.front() {
            match self.link.send(frame) {
                Ok(_) => {
                    self.queues.outgoing.pop_front();
                }
                Err(error)
                    if error.kind() == ErrorKind::WouldBlock
                        || error.raw_os_error() == Some(libc::ENOBUFS) =>
                {
                    break;
                }
                Err(error) => panic!("{error}"),
            }
        }
        thread::sleep(Duration::from_micros(100));
    }
}

fn advance(socket: &mut Socket, client: &mut Client, payload: &[u8]) {
    if client.finished {
        return;
    }
    if socket.can_send() && client.sent < payload.len() {
        client.sent += socket.send_slice(&payload[client.sent..]).unwrap();
    }
    if !client.closed && client.sent == payload.len() {
        socket.close();
        client.closed = true;
    }
    while socket.can_recv() {
        socket
            .recv(|data| {
                client.outcome.received.extend_from_slice(data);
                (data.len(), ())
            })
            .unwrap();
    }
    match socket.state() {
        State::TimeWait => client.finished = true,
        State::Closed => {
            client.finished = true;
            // A clean close of both sides passes through TimeWait first.
            client.outcome.reset = true;
        }
        _ => {}
    }
}
