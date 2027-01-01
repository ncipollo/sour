//! `sour exec`: runs a command in a running `sour` VM by way of `tart exec`.

use std::error::Error;
use std::fmt;
use std::io;
use std::os::unix::process::ExitStatusExt;
use std::process::Command;

use crate::feature::command::{CommandError, SystemRunner};
use crate::feature::vm::tart::{self, TART, TartError, VmInfo};
use crate::feature::vm::{THROWAWAY_PREFIX, VmName};
use crate::feature::watchdog::{self, Scope};

/// What to run and where.
#[derive(Debug, Clone)]
pub struct ExecRequest {
    /// The VM to use. Without it, the only running `sour` VM.
    pub vm: Option<VmName>,
    /// Keep standard input open for the command.
    pub interactive: bool,
    /// Give the command a terminal.
    pub tty: bool,
    pub command: Vec<String>,
}

#[derive(Debug)]
pub enum ExecError {
    Tart(TartError),
    NoVm,
    /// More than one is running, so there is no telling which is meant.
    Ambiguous(Vec<String>),
    NoCommand,
    Start(io::Error),
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tart(error) => error.fmt(f),
            Self::NoVm => write!(f, "no sour VM is running; start one with `sour run`"),
            Self::Ambiguous(names) => write!(
                f,
                "more than one sour VM is running, name one: {}",
                names.join(", ")
            ),
            Self::NoCommand => write!(f, "no command given; put it after `--`"),
            Self::Start(error) => write!(f, "cannot run `{TART} exec`: {error}"),
        }
    }
}

impl Error for ExecError {}

impl From<TartError> for ExecError {
    fn from(error: TartError) -> Self {
        Self::Tart(error)
    }
}

/// Runs the command and returns its exit status, with standard input, output and error passed
/// straight through.
pub fn exec(request: &ExecRequest) -> Result<u8, ExecError> {
    if request.command.is_empty() {
        return Err(ExecError::NoCommand);
    }
    let vm = match &request.vm {
        Some(vm) => vm.clone(),
        None => only_running_vm(&tart::list(&SystemRunner)?)?,
    };
    run_in(&vm, request)
}

/// The one running VM that a `sour run` started.
fn only_running_vm(vms: &[VmInfo]) -> Result<VmName, ExecError> {
    let mut names: Vec<&str> = vms
        .iter()
        .filter(|vm| vm.is_local() && vm.running && vm.name.starts_with(THROWAWAY_PREFIX))
        .map(|vm| vm.name.as_str())
        .collect();
    names.sort_unstable();
    match names[..] {
        [] => Err(ExecError::NoVm),
        [name] => VmName::new(name).map_err(|_| ExecError::NoVm),
        _ => Err(ExecError::Ambiguous(
            names.into_iter().map(str::to_owned).collect(),
        )),
    }
}

fn tart_args(vm: &VmName, request: &ExecRequest) -> Vec<String> {
    let mut args = vec!["exec".to_owned()];
    if request.interactive {
        args.push("-i".to_owned());
    }
    if request.tty {
        args.push("-t".to_owned());
    }
    args.push(vm.as_str().to_owned());
    args.extend(request.command.iter().cloned());
    args
}

fn run_in(vm: &VmName, request: &ExecRequest) -> Result<u8, ExecError> {
    let mut command = Command::new(TART);
    command.args(tart_args(vm, request));
    // Stays in the terminal's process group, so that Ctrl-C reaches it.
    let watch = watchdog::watch(&mut command, Scope::Tree).map_err(ExecError::Start)?;
    let mut child = command.spawn().map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => {
            ExecError::Tart(TartError::Command(CommandError::NotFound(TART.to_owned())))
        }
        _ => ExecError::Start(error),
    })?;
    let guard = watch.guard(child.id());
    let status = child.wait().map_err(ExecError::Start)?;
    guard.release();
    Ok(exit_code(&status))
}

/// As a shell reports it: the status, or 128 plus the signal that ended the process.
fn exit_code(status: &std::process::ExitStatus) -> u8 {
    let code = status
        .code()
        .or_else(|| status.signal().map(|signal| 128 + signal))
        .unwrap_or(1);
    u8::try_from(code).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vm(name: &str, running: bool, source: &str) -> VmInfo {
        VmInfo {
            name: name.to_owned(),
            source: source.to_owned(),
            running,
        }
    }

    fn request(vm: Option<&str>, interactive: bool, tty: bool) -> ExecRequest {
        ExecRequest {
            vm: vm.map(|name| VmName::new(name).unwrap()),
            interactive,
            tty,
            command: vec!["zsh".to_owned(), "-c".to_owned(), "ls -l".to_owned()],
        }
    }

    #[test]
    fn the_only_running_sour_vm_is_chosen() {
        let vms = [
            vm("sour-golden-base", true, "local"),
            vm("sour-run-1-aa", false, "local"),
            vm("sour-run-2-bb", true, "local"),
            vm("sour-run-3-cc", true, "OCI"),
        ];
        assert_eq!(only_running_vm(&vms).unwrap().as_str(), "sour-run-2-bb");
    }

    #[test]
    fn none_running_is_an_error() {
        let vms = [vm("sour-run-1-aa", false, "local")];
        assert!(matches!(only_running_vm(&vms), Err(ExecError::NoVm)));
    }

    #[test]
    fn several_running_are_listed() {
        let vms = [
            vm("sour-run-2-bb", true, "local"),
            vm("sour-run-1-aa", true, "local"),
        ];
        let error = only_running_vm(&vms).unwrap_err();
        assert_eq!(
            error.to_string(),
            "more than one sour VM is running, name one: sour-run-1-aa, sour-run-2-bb"
        );
    }

    #[test]
    fn flags_come_before_the_vm_and_the_command_follows_it() {
        let args = tart_args(&VmName::new("v").unwrap(), &request(None, true, true));
        assert_eq!(args, ["exec", "-i", "-t", "v", "zsh", "-c", "ls -l"]);
        let args = tart_args(&VmName::new("v").unwrap(), &request(None, false, false));
        assert_eq!(args, ["exec", "v", "zsh", "-c", "ls -l"]);
    }

    #[test]
    fn an_empty_command_is_an_error() {
        let mut empty = request(Some("v"), false, false);
        empty.command.clear();
        assert!(matches!(exec(&empty), Err(ExecError::NoCommand)));
    }

    #[test]
    fn exit_codes_follow_the_shell() {
        use std::os::unix::process::ExitStatusExt;
        use std::process::ExitStatus;
        assert_eq!(exit_code(&ExitStatus::from_raw(3 << 8)), 3);
        assert_eq!(exit_code(&ExitStatus::from_raw(9)), 137);
    }
}
