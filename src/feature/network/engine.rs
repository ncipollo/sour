//! The loop that moves frames between the socket and the stack.

use std::io;
use std::net::SocketAddr;
use std::os::unix::net::UnixDatagram as StdDatagram;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::UnixDatagram;
use tokio::sync::Notify;
use tokio::time;

use crate::feature::network::MAX_FRAME;
use crate::feature::network::stack::{MEMORY_LIMIT, Stack};

/// Frames taken per turn, so a busy guest cannot keep replies from being sent.
const BATCH: usize = 128;
/// A full socket does not reliably signal when it has room again, so sending is retried.
const RETRY: Duration = Duration::from_millis(1);
const IDLE: Duration = Duration::from_secs(1);

/// Serves the guest until the link fails. Returns why.
pub(super) async fn run(link: StdDatagram, proxy: SocketAddr) -> io::Error {
    let link = match UnixDatagram::from_std(link) {
        Ok(link) => link,
        Err(error) => return error,
    };
    let wake = Arc::new(Notify::new());
    let mut stack = Stack::new(proxy, Arc::clone(&wake), MEMORY_LIMIT);
    loop {
        if let Err(error) = turn(&link, &mut stack, &wake).await {
            return error;
        }
    }
}

async fn turn(link: &UnixDatagram, stack: &mut Stack, wake: &Notify) -> io::Result<()> {
    stack.service();
    let blocked = flush(link, stack)?;
    let timer = stack
        .poll_delay()
        .map_or(IDLE, |delay| Duration::from_micros(delay.total_micros()));
    let timer = if blocked { RETRY } else { timer.min(IDLE) };
    tokio::select! {
        ready = link.readable() => {
            ready?;
            drain(link, stack)?;
        }
        () = wake.notified() => {}
        () = time::sleep(timer) => {}
    }
    Ok(())
}

fn drain(link: &UnixDatagram, stack: &mut Stack) -> io::Result<()> {
    // One byte over, so that an oversized frame is seen as such and not as a truncated one.
    let mut buffer = [0; MAX_FRAME + 1];
    for _ in 0..BATCH {
        match link.try_recv(&mut buffer) {
            Ok(length) => stack.ingest(&buffer[..length]),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => break,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Sends what the stack produced. Returns whether the socket filled up first.
fn flush(link: &UnixDatagram, stack: &mut Stack) -> io::Result<bool> {
    while let Some(frame) = stack.queues.outgoing.front() {
        match link.try_send(frame) {
            Ok(_) => {
                stack.queues.outgoing.pop_front();
            }
            Err(error) if is_full(&error) => return Ok(true),
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

fn is_full(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::WouldBlock || error.raw_os_error() == Some(libc::ENOBUFS)
}
