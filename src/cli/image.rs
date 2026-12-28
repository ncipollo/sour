use std::process::ExitCode;

use clap::{Args, Subcommand};

use crate::cli::report;
use crate::feature::stub;

#[derive(Args)]
pub struct ImageArgs {
    #[command(subcommand)]
    command: ImageCommand,
}

#[derive(Subcommand)]
enum ImageCommand {
    /// Build the golden VM image.
    Build,
}

pub fn run(args: ImageArgs) -> ExitCode {
    match args.command {
        ImageCommand::Build => report(stub::not_implemented("image build")),
    }
}
