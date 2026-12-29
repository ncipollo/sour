use std::fmt;
use std::path::PathBuf;

/// Why an `[env]` entry is unusable.
#[derive(Debug)]
pub enum EnvError {
    InvalidName(String),
    ReservedName(String),
    InvalidValue(String),
    Reference(String),
    Duplicate { name: String, first: PathBuf },
}

impl fmt::Display for EnvError {
    // User-supplied text is debug-formatted so that the message stays on one line.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(name) => {
                write!(f, "invalid environment variable name {name:?}")
            }
            Self::ReservedName(name) => {
                write!(f, "the environment variable {name} is set by sour")
            }
            Self::InvalidValue(name) => {
                write!(f, "the value of {name} has a control character")
            }
            Self::Duplicate { name, first } => {
                write!(f, "{name} is already set in {first:?}")
            }
            Self::Reference(name) => write!(
                f,
                "the value of {name} has a `${{{{` reference; `[env]` values are literal"
            ),
        }
    }
}
