//! The host side of one relayed connection: a TCP stream to the proxy, joined to the stack by
//! bounded channels so that a slow side slows the other down.

use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{Notify, mpsc};

pub(super) const CHUNK: usize = 16 * 1024;
/// Chunks in flight in each direction of one connection.
const DEPTH: usize = 4;

#[derive(Debug)]
pub(super) enum FromProxy {
    Data(Vec<u8>),
    /// The proxy finished sending.
    End,
    /// The proxy is unreachable or the connection broke.
    Reset,
}

/// The stack's ends of the channels.
#[derive(Debug)]
pub(super) struct Relay {
    /// Dropped when the guest finishes sending.
    pub to_proxy: Option<mpsc::Sender<Vec<u8>>>,
    pub from_proxy: mpsc::Receiver<FromProxy>,
}

/// Connects to the proxy, and only to the proxy. `wake` is signalled whenever the stack has
/// something new to look at.
pub(super) fn open(proxy: SocketAddr, wake: Arc<Notify>) -> Relay {
    let (to_proxy, outgoing) = mpsc::channel(DEPTH);
    let (incoming, from_proxy) = mpsc::channel(DEPTH);
    tokio::spawn(async move {
        match TcpStream::connect(proxy).await {
            Ok(stream) => {
                let (reader, writer) = stream.into_split();
                let ((), received) = tokio::join!(
                    send(writer, outgoing, &wake),
                    receive(reader, &incoming, &wake)
                );
                if received.is_err() {
                    let _ = incoming.send(FromProxy::Reset).await;
                }
            }
            Err(_) => {
                let _ = incoming.send(FromProxy::Reset).await;
            }
        }
        wake.notify_one();
    });
    Relay {
        to_proxy: Some(to_proxy),
        from_proxy,
    }
}

// A failed write only ends this direction: the proxy may have answered and stopped reading, and
// the answer still has to reach the guest.
async fn send(mut writer: OwnedWriteHalf, mut chunks: mpsc::Receiver<Vec<u8>>, wake: &Notify) {
    while let Some(chunk) = chunks.recv().await {
        wake.notify_one();
        if writer.write_all(&chunk).await.is_err() {
            return;
        }
    }
    let _ = writer.shutdown().await;
}

async fn receive(
    mut reader: OwnedReadHalf,
    events: &mpsc::Sender<FromProxy>,
    wake: &Notify,
) -> io::Result<()> {
    // An error from `reserve` or `closed` means the stack dropped the connection.
    while let Ok(permit) = events.reserve().await {
        let mut buffer = vec![0; CHUNK];
        let length = tokio::select! {
            read = reader.read(&mut buffer) => read?,
            () = events.closed() => break,
        };
        if length == 0 {
            permit.send(FromProxy::End);
            wake.notify_one();
            break;
        }
        buffer.truncate(length);
        permit.send(FromProxy::Data(buffer));
        wake.notify_one();
    }
    Ok(())
}
