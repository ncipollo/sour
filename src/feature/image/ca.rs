//! Creates the per-install proxy CA ahead of the first run, so the image can trust it.

use std::path::PathBuf;

use tokio::runtime::Runtime;

use crate::feature::data_dir::{self, data_dir};
use crate::feature::image::ImageError;
use crate::feature::policy::CompiledPolicy;
use crate::feature::proxy::mitmdump::{Mitmdump, any_loopback_port};
use crate::feature::proxy::{Proxy, ProxyConfig, ProxyHandle};

/// The path of the public certificate, creating the CA if there is none.
pub fn ensure_ca() -> Result<PathBuf, ImageError> {
    let data_dir = data_dir().ok_or(ImageError::NoHome)?;
    let certificate = data_dir::ca_certificate(&data_dir);
    if !certificate.is_file() {
        let runtime = Runtime::new().map_err(ImageError::Start)?;
        runtime.block_on(start_once(data_dir))?;
    }
    Ok(certificate)
}

// The proxy generates its CA when it first starts. It is given a policy that allows nothing.
async fn start_once(data_dir: PathBuf) -> Result<(), ImageError> {
    let config = ProxyConfig {
        listen: any_loopback_port(),
        policy: CompiledPolicy {
            version: 1,
            allow: Vec::new(),
            deny: Vec::new(),
            inject: Vec::new(),
        },
        injected: Vec::new(),
        status_path: data_dir.join("ca-setup/ready.jsonl"),
        recording: None,
        data_dir,
    };
    Mitmdump::default().start(config).await?.stop().await;
    Ok(())
}
