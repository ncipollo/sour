use std::error::Error;
use std::fmt;
use std::io;
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug)]
pub enum ProxyError {
    NotLoopback(IpAddr),
    Io { path: PathBuf, source: io::Error },
    Insecure(PathBuf),
    UnexpectedConfig(PathBuf),
    Spawn(io::Error),
    Exited { status: String, output: PathBuf },
    NotReady { timeout: Duration, output: PathBuf },
}

impl fmt::Display for ProxyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotLoopback(ip) => write!(f, "the proxy may only listen on loopback, not {ip}"),
            Self::Io { path, source } => write!(f, "cannot prepare {path:?}: {source}"),
            Self::Insecure(path) => write!(
                f,
                "{path:?} must be a directory only you can access; run `chmod 700` on it"
            ),
            Self::UnexpectedConfig(path) => write!(
                f,
                "remove {path:?}: a proxy configuration file could weaken the policy"
            ),
            Self::Spawn(source) => write!(f, "cannot start the proxy: {source}"),
            Self::Exited { status, output } => {
                write!(
                    f,
                    "the proxy stopped before it was ready ({status}); see {output:?}"
                )
            }
            Self::NotReady { timeout, output } => write!(
                f,
                "the proxy did not load the policy within {}s; see {output:?}",
                timeout.as_secs()
            ),
        }
    }
}

impl Error for ProxyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } | Self::Spawn(source) => Some(source),
            _ => None,
        }
    }
}
