//! The backend that runs the user-installed `mitmdump` with the project's policy addon.
//!
//! `mitmdump` keeps proxying when an addon fails to load, so it is not treated as ready until the
//! addon itself reports the hash of the policy it loaded.

mod args;
mod files;
mod input;
mod locate;
mod process;
mod ready;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::time;

use crate::feature::data_dir;
use crate::feature::proxy::{Proxy, ProxyConfig, ProxyError, ProxyHandle};
use files::RunFiles;
pub use locate::program;
use process::ProxyProcess;
use ready::ReadyLog;

const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Debug, Clone)]
pub struct Mitmdump {
    program: PathBuf,
    startup_timeout: Duration,
}

impl Default for Mitmdump {
    fn default() -> Self {
        Self {
            program: program(data_dir::data_dir().as_deref()),
            startup_timeout: STARTUP_TIMEOUT,
        }
    }
}

impl Proxy for Mitmdump {
    type Handle = MitmdumpHandle;

    async fn start(&self, config: ProxyConfig) -> Result<MitmdumpHandle, ProxyError> {
        if !config.listen.ip().is_loopback() {
            return Err(ProxyError::NotLoopback(config.listen.ip()));
        }
        let files = RunFiles::prepare(&config)?;
        let log = ReadyLog::open(&config.status_path, files.policy_hash.clone())?;
        let args = args::build(config.listen, &files);
        let input = input::encode(&config.injected);
        let mut process =
            ProxyProcess::spawn(&self.program, &args, &files.output, input.is_some())?;
        let port = self
            .wait_until_ready(&mut process, input, log, &files)
            .await?;
        Ok(MitmdumpHandle {
            listen_addr: SocketAddr::new(config.listen.ip(), port),
            ca_certificate: data_dir::ca_certificate(&config.data_dir),
            process,
        })
    }
}

impl Mitmdump {
    async fn wait_until_ready(
        &self,
        process: &mut ProxyProcess,
        input: Option<Vec<u8>>,
        mut log: ReadyLog,
        files: &RunFiles,
    ) -> Result<u16, ProxyError> {
        let poll = async {
            // Inside the timeout: a proxy that never reads would otherwise block the write.
            if let (Some(bytes), Some(pipe)) = (input, process.take_input()) {
                input::send(pipe, &bytes).await;
            }
            loop {
                // Checked first, so a proxy that reported ready and then died is not accepted.
                if let Some(status) = process.exit_status() {
                    return Err(ProxyError::Exited {
                        status,
                        output: files.output.clone(),
                    });
                }
                if let Some(port) = log.ready_port()? {
                    return Ok(port);
                }
                time::sleep(POLL_INTERVAL).await;
            }
        };
        let result = time::timeout(self.startup_timeout, poll).await;
        let result = result.unwrap_or_else(|_| {
            Err(ProxyError::NotReady {
                timeout: self.startup_timeout,
                output: files.output.clone(),
            })
        });
        if result.is_err() {
            process.kill().await;
        }
        result
    }
}

#[derive(Debug)]
pub struct MitmdumpHandle {
    listen_addr: SocketAddr,
    ca_certificate: PathBuf,
    process: ProxyProcess,
}

impl ProxyHandle for MitmdumpHandle {
    fn listen_addr(&self) -> SocketAddr {
        self.listen_addr
    }

    fn ca_cert_path(&self) -> &Path {
        &self.ca_certificate
    }

    async fn wait_exit(&mut self) -> String {
        self.process.wait().await
    }

    async fn stop(mut self) {
        self.process.stop().await;
    }
}

/// The address to ask for when any loopback port will do.
pub fn any_loopback_port() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, 0))
}

#[cfg(test)]
mod tests;
