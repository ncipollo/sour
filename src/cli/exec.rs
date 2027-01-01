use std::process::ExitCode;

use clap::Args;

use crate::cli::report;
use crate::feature::exec::{self, ExecRequest};
use crate::feature::vm::VmName;

#[derive(Args)]
pub struct ExecArgs {
    /// The VM to use [default: the only running `sour run` VM].
    vm: Option<VmName>,
    /// Keep standard input open, to pipe text into the command.
    #[arg(short, long)]
    interactive: bool,
    /// Give the command a terminal.
    #[arg(short, long)]
    tty: bool,
    /// The command to run, after `--`. It is not run in a shell.
    #[arg(last = true, value_name = "COMMAND")]
    command: Vec<String>,
}

pub fn run(args: ExecArgs) -> ExitCode {
    let request = ExecRequest {
        vm: args.vm,
        interactive: args.interactive,
        tty: args.tty,
        command: args.command,
    };
    match exec::exec(&request) {
        Ok(code) => ExitCode::from(code),
        Err(error) => report(Err(error)),
    }
}
