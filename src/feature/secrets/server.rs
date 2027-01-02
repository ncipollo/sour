//! How the proxy asks for a value. A private Unix socket in the run's directory carries one JSON
//! line each way, so that a value never touches the disk or the process list:
//!
//! - request: `{"host": "api.example.com", "header": "Authorization"}`
//! - reply: `{"value": "..."}`, or `{"error": "..."}` with a message that holds no value.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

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

/// Serves the socket until dropped, which also removes it. Needs a running Tokio runtime.
#[derive(Debug)]
pub struct SecretServer {
    path: PathBuf,
    task: JoinHandle<()>,
}

impl SecretServer {
    pub fn bind(path: &Path, injector: Arc<Injector>) -> io::Result<Self> {
        // A leftover of a run that crashed.
        let _ = fs::remove_file(path);
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        let task = tokio::spawn(accept(listener, injector));
        Ok(Self {
            path: path.to_owned(),
            task,
        })
    }
}

impl Drop for SecretServer {
    fn drop(&mut self) {
        self.task.abort();
        let _ = fs::remove_file(&self.path);
    }
}

async fn accept(listener: UnixListener, injector: Arc<Injector>) {
    while let Ok((stream, _)) = listener.accept().await {
        tokio::spawn(serve(stream, Arc::clone(&injector)));
    }
}

async fn serve(stream: UnixStream, injector: Arc<Injector>) {
    let (read, mut write) = stream.into_split();
    let mut lines = BufReader::new(read.take(MAX_INPUT)).lines();
    // A connection that breaks off has nobody to tell.
    while let Ok(Some(line)) = lines.next_line().await {
        let reply = answer(&line, &injector).await;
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
