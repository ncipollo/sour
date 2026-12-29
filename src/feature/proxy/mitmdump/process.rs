use std::ffi::OsString;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::process::{Child, ChildStdin, Command};
use tokio::time;

use crate::feature::proxy::ProxyError;
use crate::feature::proxy::mitmdump::files::io_error;
use crate::feature::watchdog::{self, Guard, Scope};

const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// The proxy and everything it spawns, in a process group of its own. A packaged `mitmdump` is a
/// launcher with a child that does the serving, so killing only the launcher is not enough.
#[derive(Debug)]
pub(super) struct ProxyProcess {
    /// Kills the group when dropped. Cleared once it has, so a reused id is never signalled.
    /// Before `child`, so that it is dropped while the id is still the child's.
    group: Option<Guard>,
    child: Child,
}

impl ProxyProcess {
    pub(super) fn spawn(
        program: &Path,
        args: &[OsString],
        output: &Path,
        takes_input: bool,
    ) -> Result<Self, ProxyError> {
        let stdout = OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(output)
            .map_err(|source| io_error(output, source))?;
        let stderr = stdout
            .try_clone()
            .map_err(|source| io_error(output, source))?;
        let mut command = Command::new(program);
        command
            .args(args)
            .stdin(if takes_input {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(stdout)
            .stderr(stderr)
            // Would write the TLS session keys of every connection to a file.
            .env_remove("SSLKEYLOGFILE")
            .env_remove("MITMPROXY_SSLKEYLOGFILE")
            .kill_on_drop(true);
        let watch =
            watchdog::watch(command.as_std_mut(), Scope::Group).map_err(ProxyError::Spawn)?;
        let child = command.spawn().map_err(ProxyError::Spawn)?;
        let group = child.id().map(|id| watch.guard(id));
        Ok(Self { group, child })
    }

    /// The pipe to the proxy's standard input, the first time it is asked for.
    pub(super) fn take_input(&mut self) -> Option<ChildStdin> {
        self.child.stdin.take()
    }

    /// Describes the exit if the process has ended.
    pub(super) fn exit_status(&mut self) -> Option<String> {
        match self.child.try_wait() {
            Ok(None) => None,
            Ok(Some(status)) => Some(status.to_string()),
            Err(error) => Some(error.to_string()),
        }
    }

    pub(super) async fn wait(&mut self) -> String {
        let status = match self.child.wait().await {
            Ok(status) => status.to_string(),
            Err(error) => error.to_string(),
        };
        // Kills what the launcher left behind.
        self.group = None;
        status
    }

    /// Asks the proxy to exit, then kills whatever is left.
    pub(super) async fn stop(&mut self) {
        if let Some(group) = &self.group {
            group.signal(libc::SIGTERM);
        }
        // On timeout the kill below does the job.
        let _ = time::timeout(STOP_TIMEOUT, self.child.wait()).await;
        self.kill().await;
    }

    pub(super) async fn kill(&mut self) {
        self.group = None;
        // Fails only if the process was already reaped.
        let _ = self.child.kill().await;
    }
}
