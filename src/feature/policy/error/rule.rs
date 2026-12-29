use std::fmt;

/// Why the host, ports or methods of a rule are unusable.
#[derive(Debug)]
pub enum RuleError {
    EmptyHost,
    InvalidHost(String),
    InvalidWildcard(String),
    NoPorts(String),
    InvalidPort { host: String, port: i64 },
    NoMethods(String),
    InvalidMethod(String),
}

impl fmt::Display for RuleError {
    // User-supplied text is debug-formatted so that the message stays on one line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyHost => write!(f, "policy has an empty host"),
            Self::InvalidHost(host) => write!(f, "invalid host {host:?}"),
            Self::InvalidWildcard(host) => write!(
                f,
                "malformed wildcard {host:?}; only `*.` before a name of two or more labels is allowed"
            ),
            Self::NoPorts(host) => write!(f, "host {host:?} has an empty `ports` list"),
            Self::InvalidPort { host, port } => {
                write!(f, "invalid port {port} for host {host:?}; use 1-65535")
            }
            Self::NoMethods(host) => write!(f, "host {host:?} has an empty `methods` list"),
            Self::InvalidMethod(method) => write!(f, "invalid method {method:?}"),
        }
    }
}
