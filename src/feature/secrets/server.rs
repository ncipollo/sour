//! How the proxy asks for a value. A private Unix socket in the run's directory carries one JSON
//! line each way, so that a value never touches the disk or the process list:
//!
//! - request: `{"host": "api.example.com", "header": "Authorization"}`
//! - reply: `{"value": "..."}`, or `{"error": "..."}` with a message that holds no value.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::task::JoinHandle;

use crate::feature::secrets::Injector;

/// Far more than a request needs.
const MAX_INPUT: u64 = 64 * 1024;

#[derive(Deserialize)]
struct Request {
    host: String,
    header: String,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Reply<'a> {
    Value(&'a str),
    Error(&'a str),
}

/// The injector that answers, which can be replaced while the server runs.
#[derive(Debug, Clone)]
pub struct Injectors(Arc<RwLock<Arc<Injector>>>);

impl Injectors {
    fn new(injector: Arc<Injector>) -> Self {
        Self(Arc::new(RwLock::new(injector)))
    }

    fn current(&self) -> Arc<Injector> {
        let guard = self.0.read().unwrap_or_else(|error| error.into_inner());
        Arc::clone(&guard)
    }

    /// From the next question on. One being answered finishes with the old one.
    pub fn replace(&self, injector: Arc<Injector>) {
        let mut guard = self.0.write().unwrap_or_else(|error| error.into_inner());
        *guard = injector;
    }
}

/// Serves the socket until dropped, which also removes it. Needs a running Tokio runtime.
#[derive(Debug)]
pub struct SecretServer {
    path: PathBuf,
    task: JoinHandle<()>,
    injectors: Injectors,
}

impl SecretServer {
    pub fn bind(path: &Path, injector: Arc<Injector>) -> io::Result<Self> {
        // A leftover of a run that crashed.
        let _ = fs::remove_file(path);
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        let injectors = Injectors::new(injector);
        let task = tokio::spawn(accept(listener, injectors.clone()));
        Ok(Self {
            path: path.to_owned(),
            task,
            injectors,
        })
    }

    /// For replacing the injector, as a reload of the policy does.
    pub fn injectors(&self) -> Injectors {
        self.injectors.clone()
    }
}

impl Drop for SecretServer {
    fn drop(&mut self) {
        self.task.abort();
        let _ = fs::remove_file(&self.path);
    }
}

async fn accept(listener: UnixListener, injectors: Injectors) {
    while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(serve(stream, injectors.clone()));
    }
}

async fn serve(stream: UnixStream, injectors: Injectors) {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read.take(MAX_INPUT)).lines();
    // A connection that breaks off has nobody to tell.
    while let Ok(Some(line)) = lines.next_line().await {
        let reply = answer(&line, &injectors.current()).await;
        if write.write_all(reply.as_bytes()).await.is_err() {
            return;
        }
    }
}

/// The reply line, with its line break.
async fn answer(line: &str, injector: &Injector) -> String {
    let Ok(request) = serde_json::from_str::<Request>(line) else {
        return reply(&Reply::Error(
            "cannot inject: the request is not understood",
        ));
    };
    match injector.value(&request.host, &request.header).await {
        Ok(secret) => reply(&Reply::Value(secret.expose())),
        Err(error) => reply(&Reply::Error(&error.to_string())),
    }
}

fn reply(reply: &Reply<'_>) -> String {
    // Serializing a string cannot fail.
    let mut line = serde_json::to_string(reply).unwrap_or_default();
    line.push('\n');
    line
}

#[cfg(test)]
mod tests;
