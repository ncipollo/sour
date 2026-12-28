use std::error::Error;
use std::fmt;

/// Error returned by commands that are declared but not built yet.
#[derive(Debug)]
pub struct NotImplemented {
    command: &'static str,
}

impl fmt::Display for NotImplemented {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}` is not implemented yet", self.command)
    }
}

impl Error for NotImplemented {}

/// Always fails with [`NotImplemented`] for the named command.
pub fn not_implemented(command: &'static str) -> Result<(), NotImplemented> {
    Err(NotImplemented { command })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_names_the_command() {
        let error = not_implemented("image build").unwrap_err();
        assert_eq!(error.to_string(), "`image build` is not implemented yet");
    }
}
