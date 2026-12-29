use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixDatagram;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};

use crate::feature::vm::VmName;

/// The descriptor `tart` finds the network socket on.
const NETWORK_FD: RawFd = 3;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Display {
    #[default]
    Window,
    Headless,
}

/// How to start one VM. There is no way to build this without a network socket, because
/// `tart run` without a `--net-*` flag gives the VM unrestricted NAT.
///
/// Clipboard, audio and host directory sharing are always off.
#[derive(Debug)]
pub struct RunOptions {
    name: VmName,
    network: UnixDatagram,
    pub display: Display,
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
            output: None,
        }
    }

    /// The arguments passed to `tart`.
    pub fn args(&self) -> Vec<String> {
        let mut args = vec![
            "run".to_owned(),
            format!("--net-fd={NETWORK_FD}"),
            "--no-clipboard".to_owned(),
            "--no-audio".to_owned(),
        ];
        if self.display == Display::Headless {
            args.push("--no-graphics".to_owned());
        }
        args.push(self.name.as_str().to_owned());
        args
    }

    /// Starts `program`, normally `tart`, in its own process group so that a terminal's Ctrl-C
    /// reaches only `sour`. The parent's copy of the guest socket is closed on return.
    pub fn spawn(mut self, program: &Path) -> io::Result<Child> {
        let socket = self.network.as_raw_fd();
        let mut command = Command::new(program);
        if let Some(output) = self.output.take() {
            command.stdout(output.try_clone()?).stderr(output);
        }
        command
            .args(self.args())
            .stdin(Stdio::null())
            .process_group(0);
        // SAFETY: the closure only calls `dup2` and `fcntl`, which are async-signal-safe.
        unsafe {
            command.pre_exec(move || pass_as_network_fd(socket));
        }
        let _reserved = reserve_network_fd()?;
        command.spawn()
    }
}

/// Holds [`NETWORK_FD`] if it is free. Otherwise `spawn` could put its own error-reporting pipe
/// there, which the `dup2` in the child would overwrite.
fn reserve_network_fd() -> io::Result<Option<File>> {
    let file = File::open("/dev/null")?;
    Ok((file.as_raw_fd() == NETWORK_FD).then_some(file))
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
            ["run", "--net-fd=3", "--no-clipboard", "--no-audio", "vm"]
        );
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
                "--no-clipboard",
                "--no-audio",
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

        let (host, mut child) = loop {
            let (options, host) = options();
            match options.spawn(&stub) {
                Ok(child) => break (host, child),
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
}
