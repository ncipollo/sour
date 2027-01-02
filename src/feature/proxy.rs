//! The host proxy that enforces the policy.
//!
//! The rest of `sour` knows only the traits here, so the backend can be replaced without changing
//! the run flow or the policy format.

#[cfg(test)]
pub(crate) mod fake;
pub mod mitmdump;

mod error;

use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use error::ProxyError;

use crate::feature::policy::CompiledPolicy;
use crate::feature::secrets::Injector;

/// What a proxy needs in order to start.
#[derive(Debug, Clone)]
pub struct ProxyConfig {
    /// A loopback address. Port 0 lets the operating system choose.
    pub listen: SocketAddr,
    pub policy: CompiledPolicy,
    /// Answers for the value of each entry of `policy.inject`, when a request needs it. A backend
    /// must not write these to disk, logs or process arguments, and needs it if the policy has
    /// any inject rules.
    pub injector: Option<Arc<Injector>>,
    /// Where the proxy says it is ready. Its directory also receives the proxy's other files for
    /// this run.
    pub status_path: PathBuf,
    /// Where to record requests. Without it, they are not recorded.
    pub recording: Option<Recording>,
    /// The per-install data directory.
    pub data_dir: PathBuf,
}

pub trait Proxy {
    type Handle: ProxyHandle;

    /// Starts the proxy. Returns only once it is listening and enforcing the policy.
    fn start(
        &self,
        config: ProxyConfig,
    ) -> impl Future<Output = Result<Self::Handle, ProxyError>> + Send;
}

/// Swaps the policy of a running proxy. Apart from the handle, so that it can work while the
/// handle is waited on.
pub trait Reload: Send + Sync {
    /// Gives the proxy a policy, and the injector for its inject rules, to use from now on. A
    /// proxy that cannot take them goes on with the old ones.
    fn apply(&self, policy: &CompiledPolicy, injector: Arc<Injector>) -> Result<(), ProxyError>;
}

/// A running proxy. Dropping the handle kills it.
pub trait ProxyHandle: Send {
    type Reloader: Reload + 'static;

    /// Where the proxy is listening.
    fn listen_addr(&self) -> SocketAddr;

    fn reloader(&self) -> Self::Reloader;

    /// The public certificate that clients of the proxy have to trust.
    fn ca_cert_path(&self) -> &Path;

    /// Resolves when the proxy dies, describing how. Safe to cancel and call again.
    fn wait_exit(&mut self) -> impl Future<Output = String> + Send;

    fn stop(self) -> impl Future<Output = ()> + Send;
}

/// The database that requests are recorded in, and which run they belong to.
#[derive(Debug, Clone)]
pub struct Recording {
    pub db_path: PathBuf,
    pub run_id: String,
}
