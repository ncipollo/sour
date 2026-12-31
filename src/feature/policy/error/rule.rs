use std::fmt;

/// Why the host, ports or methods of a rule are unusable.
#[derive(Debug)]
pub enum RuleError {
    EmptyHost,
    InvalidHost(String),
    InvalidWildcard(String),
    DenyAll,
    NoPorts(String),
    InvalidPort { host: String, port: i64 },
    NoMethods(String),
    InvalidMethod(String),
    NoPaths(String),
    InvalidPath(String),
}

impl fmt::Display for RuleError {
    // User-supplied text is debug-formatted so that the message stays on one line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyHost => write!(f, "policy has an empty host"),
            Self::InvalidHost(host) => write!(f, "invalid host {host:?}"),
            Self::InvalidWildcard(host) => write!(
                f,
                "malformed wildcard {host:?}; use `*` alone, or `*.` before a name of two or more labels"
            ),
            Self::DenyAll => write!(
                f,
                "host \"*\" cannot be in a `deny` rule; without an `allow` rule everything is denied"
            ),
            Self::NoPorts(host) => write!(f, "host {host:?} has an empty `ports` list"),
            Self::InvalidPort { host, port } => {
                write!(f, "invalid port {port} for host {host:?}; use 1-65535")
            }
            Self::NoMethods(host) => write!(f, "host {host:?} has an empty `methods` list"),
            Self::InvalidMethod(method) => write!(f, "invalid method {method:?}"),
            Self::NoPaths(host) => write!(f, "host {host:?} has an empty `paths` list"),
            Self::InvalidPath(path) => write!(
                f,
                "invalid path {path:?}; use a plain path such as `/a/b`, or a prefix such as `/a/*`"
            ),
        }
    }
}
