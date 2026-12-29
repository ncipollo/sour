use std::error::Error;
use std::fmt;
use std::io;
use std::process::ExitStatus;

use crate::feature::doctor::PreflightError;
use crate::feature::image::ImageError;
use crate::feature::vm::tart::TartError;

#[derive(Debug)]
pub enum SetupError {
    Preflight(PreflightError),
    /// The setup script could not be started.
    Start(io::Error),
    /// The setup script failed and has already said why.
    Script(ExitStatus),
    Tart(TartError),
    Prompt(io::Error),
    Image(ImageError),
}

impl fmt::Display for SetupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Preflight(error) => error.fmt(f),
            Self::Start(error) => write!(f, "cannot start the setup script: {error}"),
            Self::Script(status) => write!(f, "setup failed ({status})"),
            Self::Tart(error) => error.fmt(f),
            Self::Prompt(error) => write!(f, "cannot ask about the image: {error}"),
            Self::Image(error) => error.fmt(f),
        }
    }
}

impl Error for SetupError {}

impl From<PreflightError> for SetupError {
    fn from(error: PreflightError) -> Self {
        Self::Preflight(error)
    }
}

impl From<TartError> for SetupError {
    fn from(error: TartError) -> Self {
        Self::Tart(error)
    }
}

impl From<io::Error> for SetupError {
    fn from(error: io::Error) -> Self {
        Self::Prompt(error)
    }
}

impl From<ImageError> for SetupError {
    fn from(error: ImageError) -> Self {
        Self::Image(error)
    }
}
