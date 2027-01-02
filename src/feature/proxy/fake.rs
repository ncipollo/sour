//! A proxy for testing the run flow without `mitmdump`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use crate::feature::policy::CompiledPolicy;
use crate::feature::proxy::{Proxy, ProxyConfig, ProxyError, ProxyHandle, Reload};
use crate::feature::secrets::Injector;

/// What a reload gave the proxy.
#[derive(Debug, Clone)]
pub(crate) struct Reloaded {
    pub policy: CompiledPolicy,
    pub injector: Arc<Injector>,
}

pub(crate) struct FakeProxy {
    fails_to_start: bool,
    exit: watch::Sender<bool>,
    reloads: Arc<Mutex<Vec<Reloaded>>>,
}

impl FakeProxy {
    pub(crate) fn new() -> Self {
        Self {
            fails_to_start: false,
            exit: watch::Sender::new(false),
            reloads: Arc::default(),
        }
    }

    /// Every reload, oldest first.
    pub(crate) fn reloads(&self) -> Vec<Reloaded> {
        self.reloads.lock().unwrap().clone()
    }

    pub(crate) fn failing() -> Self {
        Self {
            fails_to_start: true,
            ..Self::new()
        }
    }

    /// Makes the running proxy die.
    pub(crate) fn crash(&self) {
        self.exit.send_replace(true);
    }
}

pub(crate) struct FakeReloader {
    reloads: Arc<Mutex<Vec<Reloaded>>>,
}

impl Reload for FakeReloader {
    fn apply(&self, policy: &CompiledPolicy, injector: Arc<Injector>) -> Result<(), ProxyError> {
        let policy = policy.clone();
        self.reloads
            .lock()
            .unwrap()
            .push(Reloaded { policy, injector });
        Ok(())
    }
}

pub(crate) struct FakeHandle {
    reloads: Arc<Mutex<Vec<Reloaded>>>,
    exit: watch::Receiver<bool>,
    ca_certificate: PathBuf,
}

impl Proxy for FakeProxy {
    type Handle = FakeHandle;

    async fn start(&self, config: ProxyConfig) -> Result<FakeHandle, ProxyError> {
        if self.fails_to_start {
            return Err(ProxyError::NotLoopback(config.listen.ip()));
        }
        Ok(FakeHandle {
            reloads: Arc::clone(&self.reloads),
            exit: self.exit.subscribe(),
            ca_certificate: config.data_dir.join("ca.pem"),
        })
    }
}

impl ProxyHandle for FakeHandle {
    type Reloader = FakeReloader;

    fn reloader(&self) -> FakeReloader {
        FakeReloader {
            reloads: Arc::clone(&self.reloads),
        }
    }

    fn listen_addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], 8080))
    }

    fn ca_cert_path(&self) -> &Path {
        &self.ca_certificate
    }

    async fn wait_exit(&mut self) -> String {
        // An error means the proxy was dropped, which is also an exit.
        let _ = self.exit.wait_for(|&exited| exited).await;
        "fake exit".to_owned()
    }

    async fn stop(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::policy::CompiledPolicy;
    use crate::feature::proxy::mitmdump::any_loopback_port;

    fn config() -> ProxyConfig {
        ProxyConfig {
            listen: any_loopback_port(),
            policy: CompiledPolicy {
                version: 1,
                allow: Vec::new(),
                deny: Vec::new(),
                inject: Vec::new(),
            },
            injector: None,
            status_path: "log".into(),
            recording: None,
            data_dir: "data".into(),
        }
    }

    #[tokio::test]
    async fn behaves_like_a_proxy() {
        assert!(FakeProxy::failing().start(config()).await.is_err());
        let proxy = FakeProxy::new();
        let mut handle = proxy.start(config()).await.unwrap();
        assert_eq!(handle.listen_addr().port(), 8080);
        assert!(handle.ca_cert_path().ends_with("ca.pem"));
        proxy.crash();
        assert_eq!(handle.wait_exit().await, "fake exit");
        handle.stop().await;
    }
}
