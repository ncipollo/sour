//! Turning `[[inject]]` rules into header values, on the host. Variables are read when the run
//! starts; commands run when a request needs their value (see [`Injector`]).

mod injector;
mod server;

pub use injector::Injector;
pub use server::{Injectors, SecretServer};

use std::error::Error;
use std::ffi::OsString;
use std::fmt;
use std::process::Stdio;

use tokio::process::Command;

use crate::feature::policy::Source;
use crate::feature::watchdog::{self, Guard, Scope};

/// A header value. It has no `Display` or `Serialize`, so it cannot be written out by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// Reads a host environment variable.
pub type Variables<'a> = dyn Fn(&str) -> Option<OsString> + 'a;

/// No message carries a value, or any output of a command.
#[derive(Debug)]
pub enum SecretError {
    Variable {
        name: String,
        problem: Problem,
    },
    Command {
        host: String,
        header: String,
        problem: Problem,
    },
    /// The proxy asked for a header that no rule injects.
    NoRule {
        host: String,
        header: String,
    },
}

#[derive(Debug, Clone)]
pub enum Problem {
    Unset,
    Empty,
    NotPrintable,
    TimedOut,
    Failed(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unset => f.write_str("is not set"),
            Self::Empty => f.write_str("gave an empty value"),
            Self::NotPrintable => f.write_str("gave a value that is not one line of ASCII"),
            Self::TimedOut => f.write_str("did not finish in time"),
            Self::Failed(reason) => write!(f, "failed ({reason})"),
        }
    }
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Variable { name, problem } => {
                write!(
                    f,
                    "cannot inject: the environment variable {name} {problem}"
                )
            }
            Self::Command {
                host,
                header,
                problem,
            } => write!(
                f,
                "cannot inject: the command for header {header:?} of {host:?} {problem}"
            ),
            Self::NoRule { host, header } => {
                write!(
                    f,
                    "cannot inject: no rule for header {header:?} of {host:?}"
                )
            }
        }
    }
}

impl Error for SecretError {}

/// Where a command's error output goes.
#[derive(Clone, Copy)]
enum Errors {
    /// To the terminal, when the run starts and the user is watching.
    Show,
    /// Nowhere: a command that runs for each request would repeat its warnings.
    Hide,
}

fn error(source: &Source, host: &str, header: &str, problem: Problem) -> SecretError {
    match source {
        Source::Env(name) => SecretError::Variable {
            name: name.clone(),
            problem,
        },
        Source::Command(_) => SecretError::Command {
            host: host.to_owned(),
            header: header.to_owned(),
            problem,
        },
    }
}

fn read_variable(name: &str, variables: &Variables<'_>) -> Result<String, Problem> {
    let value = variables(name)
        .ok_or(Problem::Unset)?
        .into_string()
        .map_err(|_| Problem::NotPrintable)?;
    checked(value)
}

async fn read_command(command: &str, errors: Errors) -> Result<String, Problem> {
    checked(output_of(command, errors).await?)
}

fn checked(value: String) -> Result<String, Problem> {
    if value.is_empty() {
        return Err(Problem::Empty);
    }
    // A line break would let a value add headers of its own.
    if !value.bytes().all(|b| (b' '..=b'~').contains(&b)) {
        return Err(Problem::NotPrintable);
    }
    Ok(value)
}

/// Standard output without trailing newlines. The command stays in the terminal's process group,
/// so Ctrl-C reaches it.
async fn output_of(command: &str, errors: Errors) -> Result<String, Problem> {
    let failed = |error: std::io::Error| Problem::Failed(error.to_string());
    let mut shell = Command::new("/bin/bash");
    shell
        .args(["-c", command])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(match errors {
            Errors::Show => Stdio::inherit(),
            Errors::Hide => Stdio::null(),
        });
    // If this is cancelled, dropping the guard kills the command and what it started.
    let watch = watchdog::watch(shell.as_std_mut(), Scope::Tree).map_err(failed)?;
    let child = shell.spawn().map_err(failed)?;
    // Declared after `child`, so that it is dropped first.
    let guard = child.id().map(|id| watch.guard(id));
    let output = child.wait_with_output().await.map_err(failed)?;
    // A command may leave an agent running behind it, such as `gpg-agent`.
    guard.into_iter().for_each(Guard::release);
    if !output.status.success() {
        return Err(Problem::Failed(output.status.to_string()));
    }
    let mut text = String::from_utf8(output.stdout).map_err(|_| Problem::NotPrintable)?;
    text.truncate(text.trim_end_matches(['\n', '\r']).len());
    Ok(text)
}

#[cfg(test)]
mod tests;
