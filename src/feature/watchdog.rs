//! Makes every subprocess die when `sour` does, however it is killed.
//!
//! A `SIGKILL` cannot be caught and macOS cannot tie a child's life to its parent's, so
//! `scripts/watchdog.sh` runs beside `sour`, holding the read end of a pipe. When `sour` is gone
//! the pipe closes and the watchdog kills what is still on its list.

#[cfg(test)]
mod tests;

use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

const SCRIPT: &str = include_str!("../../scripts/watchdog.sh");
/// Keeps the pipe clear of the descriptors that are handed to children by number.
const LOWEST_DESCRIPTOR: RawFd = 10;

/// What dies with `sour`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The process group the child leads. A terminal's Ctrl-C does not reach it.
    Group,
    /// The child and its descendants. It stays in `sour`'s process group, so that it can use the
    /// terminal and Ctrl-C reaches it.
    Tree,
}

impl Scope {
    fn name(self) -> &'static str {
        match self {
            Self::Group => "group",
            Self::Tree => "tree",
        }
    }
}

/// A child that is about to be started. Dropping it takes the child off the watchdog's list.
#[derive(Debug)]
#[must_use]
pub struct Watch {
    token: u64,
    scope: Scope,
}

/// Puts the child that `command` will start on the watchdog's list. The child adds itself before
/// it runs the program, so there is no moment at which it runs unlisted.
///
/// A closure registered on `command` afterwards runs after that.
pub fn watch(command: &mut Command, scope: Scope) -> io::Result<Watch> {
    static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);
    let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
    let pipe = pipe()?.as_raw_fd();
    if scope == Scope::Group {
        command.process_group(0);
    }
    // SAFETY: the closure only calls `getpid` and `write`, which are async-signal-safe, and does
    // not allocate.
    unsafe {
        command.pre_exec(move || add(pipe, token, scope));
    }
    Ok(Watch { token, scope })
}

impl Watch {
    /// Ties the list entry to the child that was started.
    pub fn guard(self, id: u32) -> Guard {
        let group = (self.scope == Scope::Group)
            .then(|| libc::pid_t::try_from(id).ok())
            .flatten();
        Guard {
            group,
            released: false,
            watch: self,
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        tell('-', self.token);
    }
}

fn tell(change: char, token: u64) {
    if let Ok(mut pipe) = pipe() {
        // Fails only if the watchdog is gone, and its list with it.
        let _ = pipe.write_all(format!("{change} {token}\n").as_bytes());
    }
}

/// A started child. [`release`](Guard::release) it as soon as it has been reaped, before its id
/// can be reused. Dropping it instead kills the child and what it started.
#[derive(Debug)]
#[must_use]
pub struct Guard {
    group: Option<libc::pid_t>,
    released: bool,
    watch: Watch,
}

impl Guard {
    /// Signals the child's group, if it has one.
    pub fn signal(&self, signal: libc::c_int) {
        if let Some(group) = self.group {
            // SAFETY: `killpg` takes no pointers. A group that is already gone is not an error
            // worth reporting.
            unsafe { libc::killpg(group, signal) };
        }
    }

    /// The child finished by itself; anything it left running is meant to stay.
    pub fn release(mut self) {
        self.released = true;
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if self.released {
            return;
        }
        match self.watch.scope {
            Scope::Group => self.signal(libc::SIGKILL),
            // Finding the descendants is the watchdog's job. The child must still be alive then,
            // so a tree's child is not also killed on drop.
            Scope::Tree => tell('!', self.watch.token),
        }
    }
}

/// The pipe to the watchdog, which is started the first time.
fn pipe() -> io::Result<&'static File> {
    static PIPE: OnceLock<Result<File, io::ErrorKind>> = OnceLock::new();
    PIPE.get_or_init(|| start().map_err(|error| error.kind()))
        .as_ref()
        .map_err(|&kind| io::Error::new(kind, "cannot start the watchdog"))
}

fn start() -> io::Result<File> {
    let mut watchdog = Command::new("/bin/bash")
        .args(["-c", SCRIPT, "sour-watchdog"])
        .stdin(Stdio::piped())
        // So that it never holds open a pipe that `sour`'s own output goes to.
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    let input = watchdog.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?;
    above(input.as_raw_fd(), LOWEST_DESCRIPTOR).map(File::from)
}

/// A close-on-exec copy of `descriptor` numbered `lowest` or higher.
fn above(descriptor: RawFd, lowest: RawFd) -> io::Result<OwnedFd> {
    // SAFETY: both arguments are plain descriptor numbers.
    let copy = unsafe { libc::fcntl(descriptor, libc::F_DUPFD_CLOEXEC, lowest) };
    if copy < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fcntl` just made this descriptor, and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(copy) })
}

/// Writes `+ token scope pid`. It runs between `fork` and `exec`, so it must not allocate.
fn add(pipe: RawFd, token: u64, scope: Scope) -> io::Result<()> {
    let mut line = [0_u8; 64];
    let mut rest = &mut line[..];
    // SAFETY: `getpid` cannot fail.
    let id = unsafe { libc::getpid() };
    writeln!(rest, "+ {token} {} {id}", scope.name())?;
    let length = 64 - rest.len();
    // SAFETY: the buffer outlives the call. A line this short is written whole.
    let written = unsafe { libc::write(pipe, line.as_ptr().cast(), length) };
    if written < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
