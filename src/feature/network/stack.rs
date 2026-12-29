//! The TCP/IP stack behind the filter: it terminates the guest's connections to the proxy address.

mod connection;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use smoltcp::iface::{Config, Interface, SocketSet};
use smoltcp::time::{Duration, Instant};
use smoltcp::wire::{HardwareAddress, IpCidr};
use tokio::sync::Notify;

use crate::feature::network::device::FrameQueues;
use crate::feature::network::filter::{self, Accepted};
use crate::feature::network::{GATEWAY, GATEWAY_MAC, PREFIX_LENGTH, PROXY, dhcp};
use connection::Connection;

/// The most memory the guest's connections may hold. It bounds how many there can be.
pub(super) const MEMORY_LIMIT: usize = 512 * 1024 * 1024;

pub(super) struct Stack {
    pub queues: FrameQueues,
    interface: Interface,
    sockets: SocketSet<'static>,
    /// Keyed by the guest's source port: the other three parts of the address are fixed.
    connections: HashMap<u16, Connection>,
    max_connections: usize,
    proxy: SocketAddr,
    wake: Arc<Notify>,
}

impl Stack {
    pub(super) fn new(proxy: SocketAddr, wake: Arc<Notify>, memory_limit: usize) -> Self {
        let mut queues = FrameQueues::default();
        let config = Config::new(HardwareAddress::Ethernet(GATEWAY_MAC));
        let mut interface = Interface::new(config, &mut queues, Instant::now());
        interface.update_ip_addrs(|addresses| {
            // Two entries always fit.
            let _ = addresses.push(IpCidr::new(GATEWAY.into(), PREFIX_LENGTH));
            let _ = addresses.push(IpCidr::new(PROXY.into(), 32));
        });
        Self {
            queues,
            interface,
            sockets: SocketSet::new(Vec::new()),
            connections: HashMap::new(),
            max_connections: memory_limit / connection::MEMORY,
            proxy,
            wake,
        }
    }

    /// Takes one frame from the guest.
    pub(super) fn ingest(&mut self, frame: &[u8]) {
        match filter::inspect(frame) {
            None => {}
            Some(Accepted::Dhcp) => {
                if let Some(reply) = dhcp::reply(frame) {
                    self.queues.outgoing.push_back(reply);
                }
            }
            Some(Accepted::ProxyTcp {
                source_port,
                opening: true,
            }) => self.open(source_port, frame),
            Some(Accepted::Arp | Accepted::ProxyTcp { .. }) => {
                self.queues.incoming.push_back(frame.to_vec());
            }
        }
    }

    // A listening socket is added for each new connection, just before the stack sees its first
    // segment. Without one the stack answers with a reset.
    fn open(&mut self, port: u16, frame: &[u8]) {
        self.poll();
        self.reap();
        if self
            .connections
            .get(&port)
            .is_some_and(|old| old.is_finished(&self.sockets))
        {
            self.remove(port);
        }
        let added = !self.connections.contains_key(&port) && self.make_room();
        if added {
            let connection = Connection::listen(&mut self.sockets);
            self.connections.insert(port, connection);
        }
        self.queues.incoming.push_back(frame.to_vec());
        self.poll();
        if added {
            self.reap();
        }
    }

    fn make_room(&mut self) -> bool {
        if self.connections.len() < self.max_connections {
            return true;
        }
        let finished = self
            .connections
            .iter()
            .find(|(_, connection)| connection.is_finished(&self.sockets))
            .map(|(&port, _)| port);
        finished.inspect(|&port| self.remove(port)).is_some()
    }

    fn remove(&mut self, port: u16) {
        if let Some(connection) = self.connections.remove(&port) {
            self.sockets.remove(connection.handle);
        }
    }

    // Drops connections that are closed, and listeners whose handshake never happened.
    fn reap(&mut self) {
        let dead: Vec<u16> = self
            .connections
            .iter()
            .filter(|(_, connection)| connection.is_dead(&self.sockets))
            .map(|(&port, _)| port)
            .collect();
        for port in dead {
            self.remove(port);
        }
    }

    /// Moves data between the stack and the proxy, and produces the frames that follow from it.
    pub(super) fn service(&mut self) {
        self.poll();
        for connection in self.connections.values_mut() {
            connection.pump(&mut self.sockets, self.proxy, &self.wake);
        }
        self.poll();
        self.reap();
    }

    fn poll(&mut self) {
        self.interface
            .poll(Instant::now(), &mut self.queues, &mut self.sockets);
    }

    /// How long until a timer needs the stack serviced again.
    pub(super) fn poll_delay(&mut self) -> Option<Duration> {
        self.interface.poll_delay(Instant::now(), &self.sockets)
    }

    #[cfg(test)]
    pub(super) fn connection_count(&self) -> usize {
        self.connections.len()
    }
}

#[cfg(test)]
mod tests;
