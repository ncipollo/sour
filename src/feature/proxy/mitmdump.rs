//! The backend that runs the user-installed `mitmdump` with the project's policy addon.
//!
//! `mitmdump` keeps proxying when an addon fails to load, so it is not treated as ready until the
//! addon itself reports the hash of the policy it loaded.

mod args;
mod files;
mod locate;
mod process;
mod ready;

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::time;

use crate::feature::data_dir;
use crate::feature::policy::CompiledPolicy;
use crate::feature::proxy::{Proxy, ProxyConfig, ProxyError, ProxyHandle, Reload};
use crate::feature::secrets::{Injector, Injectors, SecretServer};
use files::{RunFiles, io_error, replace_file};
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
        // Listening before the proxy starts, so that it can ask as soon as a request comes.
        let secrets = serve_secrets(&files, config.injector)?;
        let mut process = ProxyProcess::spawn(&self.program, &args, &files.output)?;
        let port = self.wait_until_ready(&mut process, log, &files).await?;
        Ok(MitmdumpHandle {
            listen_addr: SocketAddr::new(config.listen.ip(), port),
            ca_certificate: data_dir::ca_certificate(&config.data_dir),
            process,
            policy: files.policy,
            secrets,
        })
    }
}

impl Mitmdump {
    async fn wait_until_ready(
        &self,
        process: &mut ProxyProcess,
        mut log: ReadyLog,
        files: &RunFiles,
    ) -> Result<u16, ProxyError> {
        let poll = async {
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
    /// The compiled policy that the addon watches.
    policy: PathBuf,
    /// Serves the proxy's questions for as long as it runs.
    secrets: Option<SecretServer>,
}

/// Rewrites the compiled policy, which the addon notices and loads.
#[derive(Debug)]
pub struct MitmdumpReloader {
    policy: PathBuf,
    injectors: Option<Injectors>,
}

impl Reload for MitmdumpReloader {
    fn apply(&self, policy: &CompiledPolicy, injector: Arc<Injector>) -> Result<(), ProxyError> {
        match &self.injectors {
            // First, so that a rule the new policy adds is answered as soon as it is in force.
            Some(injectors) => injectors.replace(injector),
            None if !policy.inject.is_empty() => {
                return Err(ProxyError::Reload(
                    "the proxy was started without a way to ask for injected values".to_owned(),
                ));
            }
            None => {}
        }
        let json =
            serde_json::to_vec(policy).map_err(|error| ProxyError::Reload(error.to_string()))?;
        replace_file(&self.policy, &json)
    }
}

impl ProxyHandle for MitmdumpHandle {
    type Reloader = MitmdumpReloader;

    fn reloader(&self) -> MitmdumpReloader {
        MitmdumpReloader {
            policy: self.policy.clone(),
            injectors: self.secrets.as_ref().map(SecretServer::injectors),
        }
    }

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

fn serve_secrets(
    files: &RunFiles,
    injector: Option<Arc<Injector>>,
) -> Result<Option<SecretServer>, ProxyError> {
    let (Some(path), Some(injector)) = (&files.secrets, injector) else {
        return Ok(None);
    };
    let server = SecretServer::bind(path, injector).map_err(|source| io_error(path, source))?;
    Ok(Some(server))
}

/// The address to ask for when any loopback port will do.
pub fn any_loopback_port() -> SocketAddr {
    SocketAddr::from((Ipv4Addr::LOCALHOST, 0))
}

#[cfg(test)]
mod tests;
