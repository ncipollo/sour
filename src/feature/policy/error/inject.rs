use std::fmt;

/// Why an `[[inject]]` rule is unusable.
#[derive(Debug)]
pub enum InjectError {
    Wildcard(String),
    NotAllowed(String),
    InvalidHeader(String),
    ReservedHeader(String),
    Duplicate { host: String, header: String },
}

impl fmt::Display for InjectError {
    // User-supplied text is debug-formatted so that the message stays on one line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Wildcard(host) => {
                write!(f, "cannot inject into {host:?}; name one exact host")
            }
            Self::NotAllowed(host) => {
                write!(f, "cannot inject into {host:?}; no `allow` rule covers it")
            }
            Self::InvalidHeader(header) => write!(f, "invalid header name {header:?}"),
            Self::ReservedHeader(header) => write!(f, "the header {header:?} cannot be injected"),
            Self::Duplicate { host, header } => {
                write!(f, "header {header:?} is injected twice for {host:?}")
            }
        }
    }
}
