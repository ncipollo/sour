use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug)]
pub enum ProxyError {
    NotLoopback(IpAddr),
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Insecure(PathBuf),
    UnexpectedConfig(PathBuf),
    Spawn(io::Error),
    Exited {
        status: String,
        output: PathBuf,
    },
    NotReady {
        timeout: Duration,
        output: PathBuf,
    },
    /// The proxy cannot take the new policy.
    Reload(String),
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
                )?;
                if missing_module(output) {
                    write!(
                        f,
                        ". This mitmproxy lacks a Python module that sour needs, as the Homebrew \
                         cask does; run `sour setup` to install one that works"
                    )?;
                }
                Ok(())
            }
            Self::Reload(reason) => write!(f, "the proxy cannot take the new policy: {reason}"),
            Self::NotReady { timeout, output } => write!(
                f,
                "the proxy did not load the policy within {}s; see {output:?}",
                timeout.as_secs()
            ),
        }
    }
}

/// Whether the proxy's output says that its Python is missing a module.
fn missing_module(output: &Path) -> bool {
    fs::read_to_string(output).is_ok_and(|text| text.contains("ModuleNotFoundError"))
}

impl Error for ProxyError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } | Self::Spawn(source) => Some(source),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exited(log: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("mitmdump.log");
        fs::write(&output, log).unwrap();
        ProxyError::Exited {
            status: "exit status: 1".to_owned(),
            output,
        }
        .to_string()
    }

    #[test]
    fn a_missing_module_points_at_setup() {
        let message =
            exited("ModuleNotFoundError: Standard library module 'sqlite3' was not found");
        assert!(message.contains("sour setup"), "{message}");
    }

    #[test]
    fn other_exits_do_not() {
        assert!(!exited("boom").contains("sour setup"));
    }
}
