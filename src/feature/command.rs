//! Running external programs, behind a trait so callers can be tested without them.

#[cfg(test)]
pub(crate) mod fake;

use std::error::Error;
use std::fmt;
use std::io;
use std::process::{Command, Stdio};

use crate::feature::watchdog::{self, Scope};

/// What a finished program reported.
#[derive(Debug, Clone, Default)]
pub struct CommandOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug)]
pub enum CommandError {
    /// The program is not on `PATH`.
    NotFound(String),
    Io {
        program: String,
        source: io::Error,
    },
    /// The program ran and reported failure.
    Failed {
        command: String,
        stderr: String,
    },
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(program) => write!(f, "`{program}` was not found on PATH"),
            Self::Io { program, source } => write!(f, "cannot run `{program}`: {source}"),
            Self::Failed { command, stderr } => {
                let reason = stderr.trim().lines().last().unwrap_or("no error output");
                write!(f, "`{command}` failed: {reason}")
            }
        }
    }
}

impl Error for CommandError {}

/// Runs programs with an argument vector, never through a shell.
pub trait CommandRunner {
    /// Runs a program to completion. A non-zero exit is not an error here.
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, CommandError>;

    /// Runs a program and returns its standard output, failing on a non-zero exit.
    fn stdout(&self, program: &str, args: &[&str]) -> Result<String, CommandError> {
        let output = self.run(program, args)?;
        if output.success {
            return Ok(output.stdout);
        }
        Err(CommandError::Failed {
            command: format!("{program} {}", args.join(" ")),
            stderr: output.stderr,
        })
    }
}

/// Runs programs on the host.
#[derive(Debug, Default)]
pub struct SystemRunner;

/// Runs programs in a process group of their own, so a terminal's Ctrl-C does not reach them.
/// For work that has to finish, such as removing a VM.
#[derive(Debug, Default)]
pub struct DetachedRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, CommandError> {
        capture(Command::new(program).args(args), program, Scope::Tree)
    }
}

impl CommandRunner for DetachedRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, CommandError> {
        capture(Command::new(program).args(args), program, Scope::Group)
    }
}

pub(crate) fn capture(
    command: &mut Command,
    program: &str,
    scope: Scope,
) -> Result<CommandOutput, CommandError> {
    let fail = |source: io::Error| match source.kind() {
        io::ErrorKind::NotFound => CommandError::NotFound(program.to_owned()),
        _ => CommandError::Io {
            program: program.to_owned(),
            source,
        },
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let watch = watchdog::watch(command, scope).map_err(fail)?;
    let child = command.spawn().map_err(fail)?;
    let guard = watch.guard(child.id());
    let output = child.wait_with_output().map_err(fail)?;
    guard.release();
    Ok(CommandOutput {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_output_without_a_shell() {
        let stdout = SystemRunner.stdout("echo", &["$HOME; true"]).unwrap();
        assert_eq!(stdout, "$HOME; true\n");
    }

    #[test]
    fn reports_missing_and_failing_programs() {
        let missing = SystemRunner.run("sour-no-such-program", &[]);
        assert!(matches!(missing, Err(CommandError::NotFound(_))));
        let failed = SystemRunner.stdout("false", &[]).unwrap_err();
        assert!(failed.to_string().contains("`false "));
    }
}
