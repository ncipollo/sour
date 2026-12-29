//! The socket pair that carries one ethernet frame per datagram.

use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixDatagram;

/// `tart`'s virtualization framework asks for a receive buffer a few times the send buffer.
const SEND_BUFFER: libc::c_int = 1024 * 1024;
const RECEIVE_BUFFER: libc::c_int = 4 * 1024 * 1024;

/// A connected pair: the host end, non-blocking, and the guest end.
pub(super) fn pair() -> io::Result<(UnixDatagram, UnixDatagram)> {
    let (host, guest) = UnixDatagram::pair()?;
    for end in [&host, &guest] {
        set_buffer(end, libc::SO_SNDBUF, SEND_BUFFER)?;
        set_buffer(end, libc::SO_RCVBUF, RECEIVE_BUFFER)?;
    }
    host.set_nonblocking(true)?;
    Ok((host, guest))
}

fn set_buffer(socket: &UnixDatagram, option: libc::c_int, size: libc::c_int) -> io::Result<()> {
    // SAFETY: the value pointer and length describe `size`, which outlives the call.
    let result = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            option,
            (&raw const size).cast(),
            size_of::<libc::c_int>() as libc::socklen_t,
        )
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
