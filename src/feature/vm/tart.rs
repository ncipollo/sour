//! Queries against the user-installed `tart` binary.

use std::error::Error;
use std::fmt;

use serde::Deserialize;

use crate::feature::command::{CommandError, CommandRunner};

pub const TART: &str = "tart";

/// One row of `tart list`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct VmInfo {
    pub name: String,
    pub source: String,
    pub running: bool,
}

impl VmInfo {
    /// Whether this is a VM on this Mac, as opposed to a cached registry image.
    pub fn is_local(&self) -> bool {
        self.source == "local"
    }
}

#[derive(Debug)]
pub enum TartError {
    Command(CommandError),
    Output(serde_json::Error),
}

impl fmt::Display for TartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Command(error) => error.fmt(f),
            Self::Output(error) => write!(f, "cannot read tart output: {error}"),
        }
    }
}

impl Error for TartError {}

impl From<CommandError> for TartError {
    fn from(error: CommandError) -> Self {
        Self::Command(error)
    }
}

/// Lists every VM and image `tart` knows about.
pub fn list(runner: &dyn CommandRunner) -> Result<Vec<VmInfo>, TartError> {
    let json = runner.stdout(TART, &["list", "--format", "json"])?;
    serde_json::from_str(&json).map_err(TartError::Output)
}

/// The guest operating system of a local VM, such as `darwin` or `linux`.
pub fn guest_os(runner: &dyn CommandRunner, name: &str) -> Result<String, TartError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "UPPERCASE")]
    struct Config {
        os: String,
    }
    let json = runner.stdout(TART, &["get", name, "--format", "json"])?;
    let config: Config = serde_json::from_str(&json).map_err(TartError::Output)?;
    Ok(config.os)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::command::fake::FakeRunner;

    #[test]
    fn reads_the_vm_list() {
        let json = r#"[{"Name":"a","Source":"local","Running":true,"Size":1}]"#;
        let runner = FakeRunner::default().succeeds("tart list --format json", json);
        let vms = list(&runner).unwrap();
        assert!(vms[0].is_local() && vms[0].running && vms[0].name == "a");
    }

    #[test]
    fn unreadable_output_is_an_error() {
        let runner = FakeRunner::default().succeeds("tart list --format json", "nope");
        assert!(matches!(list(&runner), Err(TartError::Output(_))));
    }
}
