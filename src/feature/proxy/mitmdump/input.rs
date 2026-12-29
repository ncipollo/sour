//! Secrets reach the addon on standard input, which leaves no trace on disk or in the process
//! list, as a file, an argument or an environment variable would.

use tokio::io::AsyncWriteExt;
use tokio::process::ChildStdin;

use crate::feature::secrets::Secret;

/// A JSON array of the values, or nothing to send.
pub(super) fn encode(secrets: &[Secret]) -> Option<Vec<u8>> {
    if secrets.is_empty() {
        return None;
    }
    let values: serde_json::Value = secrets.iter().map(Secret::expose).collect();
    Some(values.to_string().into_bytes())
}

/// Writes everything and closes the pipe.
pub(super) async fn send(mut pipe: ChildStdin, bytes: &[u8]) {
    // Fails only if the proxy is gone, which the caller finds out from its exit. A proxy that got
    // part of the input refuses to start.
    let _ = pipe.write_all(bytes).await;
}
