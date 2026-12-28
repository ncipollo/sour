use std::process::ExitCode;

use clap::{Args, Subcommand};

use crate::cli::report;
use crate::feature::stub;

#[derive(Args)]
pub struct PolicyArgs {
    #[command(subcommand)]
    command: PolicyCommand,
}

#[derive(Subcommand)]
enum PolicyCommand {
    /// Check a network policy file.
    Check,
}

pub fn run(args: PolicyArgs) -> ExitCode {
    match args.command {
        PolicyCommand::Check => report(stub::not_implemented("policy check")),
    }
}
