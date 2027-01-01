use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixDatagram;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use crate::feature::vm::VmName;
use crate::feature::watchdog::{self, Guard, Scope};

/// The descriptor `tart` finds the network socket on.
const NETWORK_FD: RawFd = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Display {
    #[default]
    Window,
    Headless,
}

/// An image attached to the VM beside its own disk.
#[derive(Debug)]
pub struct Disk {
    pub path: PathBuf,
    pub read_only: bool,
    /// Keeps others off the image. `tart` inherits it, so it holds while the VM runs even if
    /// `sour` is killed.
    pub lock: File,
}

impl Disk {
    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            path: self.path.clone(),
            read_only: self.read_only,
            lock: self.lock.try_clone()?,
        })
    }

    fn argument(&self) -> String {
        let option = if self.read_only { ":ro" } else { "" };
        format!("--disk={}{option}", self.path.display())
    }
}

/// How to start one VM. There is no way to build this without a network socket, because
/// `tart run` without a `--net-*` flag gives the VM unrestricted NAT.
///
/// Audio and host directory sharing are always off, and so is the clipboard unless `clipboard`
/// is set.
#[derive(Debug)]
pub struct RunOptions {
    name: VmName,
    network: UnixDatagram,
    pub display: Display,
    /// Shares the clipboard between the host and the guest.
    pub clipboard: bool,
    pub disks: Vec<Disk>,
    /// Where `tart`'s output goes. Without it, the output is inherited.
    pub output: Option<File>,
}

impl RunOptions {
    /// `network` is the guest end of the virtual network's socket pair.
    pub fn new(name: VmName, network: UnixDatagram) -> Self {
        Self {
            name,
            network,
            display: Display::default(),
            clipboard: false,
            disks: Vec::new(),
            output: None,
        }
    }

    /// The arguments passed to `tart`.
    pub fn args(&self) -> Vec<String> {
        let mut args = vec![
            "run".to_owned(),
            format!("--net-fd={NETWORK_FD}"),
            "--no-audio".to_owned(),
        ];
        if !self.clipboard {
            args.push("--no-clipboard".to_owned());
        }
        if self.display == Display::Headless {
            args.push("--no-graphics".to_owned());
        }
        args.extend(self.disks.iter().map(Disk::argument));
        args.push(self.name.as_str().to_owned());
        args
    }

    /// Starts `program`, normally `tart`, in its own process group so that a terminal's Ctrl-C
    /// reaches only `sour`. The parent's copy of the guest socket is closed on return.
    pub fn spawn(mut self, program: &Path) -> io::Result<(Child, Guard)> {
        let socket = self.network.as_raw_fd();
        let mut command = Command::new(program);
        if let Some(output) = self.output.take() {
            command.stdout(output.try_clone()?).stderr(output);
        }
        command.args(self.args()).stdin(Stdio::null());
        let watch = watchdog::watch(&mut command, Scope::Group)?;
        let locks: Vec<RawFd> = self.disks.iter().map(|d| d.lock.as_raw_fd()).collect();
        // SAFETY: the closure only calls `dup2` and `fcntl`, which are async-signal-safe, and
        // does not allocate.
        unsafe {
            command.pre_exec(move || {
                // Before the socket takes its place, which may be where a lock is now.
                locks.iter().try_for_each(|&lock| inherit(lock))?;
                pass_as_network_fd(socket)
            });
        }
        let _reserved = reserve_network_fd()?;
        let child = command.spawn()?;
        let guard = watch.guard(child.id());
        Ok((child, guard))
    }
}

/// Holds [`NETWORK_FD`] if it is free. Otherwise `spawn` could put its own error-reporting pipe
/// there, which the `dup2` in the child would overwrite.
fn reserve_network_fd() -> io::Result<Option<File>> {
    let file = File::open("/dev/null")?;
    Ok((file.as_raw_fd() == NETWORK_FD).then_some(file))
}

/// Leaves a copy of `descriptor` that stays open across `exec`, above the network socket's place.
fn inherit(descriptor: RawFd) -> io::Result<()> {
    // SAFETY: both arguments are plain descriptor numbers.
    let copy = unsafe { libc::fcntl(descriptor, libc::F_DUPFD, NETWORK_FD + 1) };
    if copy < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn pass_as_network_fd(socket: RawFd) -> io::Result<()> {
    // `dup2` onto the same descriptor would leave close-on-exec set.
    let result = if socket == NETWORK_FD {
        // SAFETY: clearing the flags of a descriptor this process owns.
        unsafe { libc::fcntl(socket, libc::F_SETFD, 0) }
    } else {
        // SAFETY: both arguments are plain descriptor numbers.
        unsafe { libc::dup2(socket, NETWORK_FD) }
    };
    if result < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::ErrorKind;
    use std::os::unix::fs::PermissionsExt;
    use std::time::Duration;

    use super::*;

    fn options() -> (RunOptions, UnixDatagram) {
        let (host, guest) = UnixDatagram::pair().unwrap();
        let name = VmName::new("vm").unwrap();
        (RunOptions::new(name, guest), host)
    }

    #[test]
    fn default_arguments() {
        let (options, _host) = options();
        assert_eq!(
            options.args(),
            ["run", "--net-fd=3", "--no-audio", "--no-clipboard", "vm"]
        );
    }

    #[test]
    fn sharing_the_clipboard_drops_the_flag() {
        let (mut options, _host) = options();
        options.clipboard = true;
        assert_eq!(options.args(), ["run", "--net-fd=3", "--no-audio", "vm"]);
    }

    #[test]
    fn headless_arguments() {
        let (mut options, _host) = options();
        options.display = Display::Headless;
        assert_eq!(
            options.args(),
            [
                "run",
                "--net-fd=3",
                "--no-audio",
                "--no-clipboard",
                "--no-graphics",
                "vm"
            ]
        );
    }

    #[test]
    fn the_socket_arrives_as_descriptor_3() {
        let dir = tempfile::tempdir().unwrap();
        let stub = dir.path().join("tart");
        fs::write(&stub, "#!/bin/sh\nprintf frame >&3\n").unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();

        let (host, mut child, _guard) = loop {
            let (options, host) = options();
            match options.spawn(&stub) {
                Ok((child, guard)) => break (host, child, guard),
                // Another test's fork can briefly hold the script open for writing.
                Err(error) if error.kind() == ErrorKind::ExecutableFileBusy => {}
                Err(error) => panic!("{error}"),
            }
        };
        assert!(child.wait().unwrap().success());
        host.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buffer = [0; 16];
        let length = host.recv(&mut buffer).unwrap();
        assert_eq!(&buffer[..length], b"frame");
    }

    fn disk(path: &str, read_only: bool, lock: File) -> Disk {
        Disk {
            path: PathBuf::from(path),
            read_only,
            lock,
        }
    }

    #[test]
    fn disks_are_attached_before_the_name() {
        let (mut options, _host) = options();
        let null = || File::open("/dev/null").unwrap();
        options.disks = vec![
            disk("/a dir/cache.asif", false, null()),
            disk("/a dir/repos.asif", true, null()),
        ];
        assert_eq!(
            options.args()[4..],
            [
                "--disk=/a dir/cache.asif",
                "--disk=/a dir/repos.asif:ro",
                "vm"
            ]
        );
    }

    /// As when `sour` is killed: its descriptors close, and the VM still has the disk.
    #[test]
    fn the_lock_lasts_as_long_as_tart() {
        let dir = tempfile::tempdir().unwrap();
        let stub = dir.path().join("tart");
        let release = dir.path().join("release");
        let script = format!(
            "#!/bin/sh\nwhile [ ! -e '{}' ]; do sleep 0.05; done\n",
            release.display()
        );
        fs::write(&stub, script).unwrap();
        fs::set_permissions(&stub, fs::Permissions::from_mode(0o755)).unwrap();
        let path = dir.path().join("lock");
        let open = || File::create(&path).unwrap();

        let (mut child, _guard) = loop {
            let (mut options, _host) = options();
            let lock = open();
            lock.lock().unwrap();
            options.disks = vec![disk("image", false, lock)];
            match options.spawn(&stub) {
                Ok(started) => break started,
                Err(error) if error.kind() == ErrorKind::ExecutableFileBusy => {}
                Err(error) => panic!("{error}"),
            }
        };
        assert!(open().try_lock().is_err(), "tart should hold the lock");
        fs::write(&release, "").unwrap();
        child.wait().unwrap();
        // Another test's fork can briefly hold a copy.
        open().lock().unwrap();
    }
}
