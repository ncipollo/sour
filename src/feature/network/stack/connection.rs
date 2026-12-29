//! One guest connection: a socket in the stack, joined to a relay.

use std::net::SocketAddr;
use std::sync::Arc;

use smoltcp::iface::{SocketHandle, SocketSet};
use smoltcp::socket::tcp::{Socket, SocketBuffer, State};
use smoltcp::time::Duration;
use tokio::sync::Notify;
use tokio::sync::mpsc::error::TrySendError;

use crate::feature::network::relay::{self, CHUNK, FromProxy, Relay};
use crate::feature::network::{PROXY, PROXY_PORT};

const BUFFER: usize = 256 * 1024;
/// What one connection can hold, both directions.
pub(super) const MEMORY: usize = 2 * BUFFER;
/// Silence from the guest, despite keep-alives, after which a connection is dropped.
const TIMEOUT: Duration = Duration::from_secs(60);
const KEEP_ALIVE: Duration = Duration::from_secs(20);

pub(super) struct Connection {
    pub handle: SocketHandle,
    /// Opened once the handshake with the guest completes.
    relay: Option<Relay>,
    /// Data from the proxy that did not yet fit in the socket.
    pending: Vec<u8>,
}

impl Connection {
    pub(super) fn listen(sockets: &mut SocketSet<'static>) -> Self {
        let mut socket = Socket::new(
            SocketBuffer::new(vec![0; BUFFER]),
            SocketBuffer::new(vec![0; BUFFER]),
        );
        socket.set_nagle_enabled(false);
        socket.set_ack_delay(None);
        socket.set_timeout(Some(TIMEOUT));
        socket.set_keep_alive(Some(KEEP_ALIVE));
        // Fails only for port 0 or an open socket.
        let _ = socket.listen((PROXY, PROXY_PORT));
        Self {
            handle: sockets.add(socket),
            relay: None,
            pending: Vec::new(),
        }
    }

    pub(super) fn is_dead(&self, sockets: &SocketSet) -> bool {
        let socket = sockets.get::<Socket>(self.handle);
        match socket.state() {
            State::Listen => true,
            // An endpoint that remains means a reset is still to be sent.
            State::Closed => socket.remote_endpoint().is_none(),
            _ => false,
        }
    }

    /// Both sides have closed, so the guest may reuse the port.
    pub(super) fn is_finished(&self, sockets: &SocketSet) -> bool {
        let state = sockets.get::<Socket>(self.handle).state();
        matches!(state, State::TimeWait | State::Closed)
    }

    pub(super) fn pump(&mut self, sockets: &mut SocketSet, proxy: SocketAddr, wake: &Arc<Notify>) {
        let socket = sockets.get_mut::<Socket>(self.handle);
        if self.relay.is_none() {
            if !matches!(socket.state(), State::Established | State::CloseWait) {
                return;
            }
            self.relay = Some(relay::open(proxy, Arc::clone(wake)));
        }
        if let Some(relay) = &mut self.relay {
            upload(socket, relay);
            download(socket, relay, &mut self.pending);
        }
    }
}

fn upload(socket: &mut Socket, relay: &mut Relay) {
    let Some(sender) = &relay.to_proxy else {
        return;
    };
    while socket.can_recv() {
        match sender.try_reserve() {
            Ok(permit) => {
                let chunk = socket.recv(|data| {
                    let length = data.len().min(CHUNK);
                    (length, data[..length].to_vec())
                });
                // Cannot fail: `can_recv` was just true.
                permit.send(chunk.unwrap_or_default());
            }
            Err(TrySendError::Full(())) => return,
            // The proxy stopped reading. Discard, so the guest is not stalled.
            Err(TrySendError::Closed(())) => {
                let _ = socket.recv(|data| (data.len(), ()));
            }
        }
    }
    if !socket.may_recv() {
        relay.to_proxy = None;
    }
}

fn download(socket: &mut Socket, relay: &mut Relay, pending: &mut Vec<u8>) {
    loop {
        if !pending.is_empty() {
            let sent = socket.send_slice(pending).unwrap_or(0);
            pending.drain(..sent);
            if !pending.is_empty() {
                return;
            }
        }
        match relay.from_proxy.try_recv() {
            Ok(FromProxy::Data(data)) => *pending = data,
            Ok(FromProxy::End) => socket.close(),
            Ok(FromProxy::Reset) => socket.abort(),
            Err(_) => return,
        }
    }
}
