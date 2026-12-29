use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::cli::doctor::{self, DoctorArgs};
use crate::cli::image::{self, ImageArgs};
use crate::cli::info::{self, InfoArgs};
use crate::cli::policy::{self, PolicyArgs};
use crate::cli::run::{self, RunArgs};
use crate::cli::setup;
use crate::cli::volume::{self, VolumeArgs};

#[derive(Parser)]
#[command(name = "sour", version, about)]
pub(crate) struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a throwaway VM behind the network policy.
    Run(RunArgs),
    /// Install or upgrade the tools sour needs.
    Setup,
    /// Check that the host prerequisites are installed.
    Doctor(DoctorArgs),
    /// Manage the golden VM image.
    Image(ImageArgs),
    /// Manage disk volumes that outlive runs.
    Volume(VolumeArgs),
    /// Work with network policy files.
    Policy(PolicyArgs),
    /// Print documentation for agents: how to set up and use sour.
    #[command(visible_alias = "instructions")]
    Info(InfoArgs),
}

/// Parses command-line arguments and runs the requested command.
pub fn run() -> ExitCode {
    route(Cli::parse())
}

fn route(cli: Cli) -> ExitCode {
    match cli.command {
        Command::Run(args) => run::run(args),
        Command::Setup => setup::run(),
        Command::Doctor(args) => doctor::run(args),
        Command::Image(args) => image::run(args),
        Command::Volume(args) => volume::run(args),
        Command::Policy(args) => policy::run(args),
        Command::Info(args) => info::run(args),
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn command_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn subcommands_parse() {
        for args in [
            &["sour", "run", "--policy", "policy.toml"][..],
            &["sour", "setup"],
            &["sour", "doctor"],
            &["sour", "image", "build"],
            &["sour", "volume", "create", "cache", "--size", "50G"],
            &["sour", "volume", "list"],
            &["sour", "volume", "delete", "cache", "--yes"],
            &[
                "sour", "run", "--policy", "p.toml", "--volume", "a", "--volume", "b:ro",
            ],
            &["sour", "policy", "check", "policy.toml"],
            &["sour", "info"],
            &["sour", "info", "run"],
            &["sour", "instructions"],
        ] {
            assert!(Cli::try_parse_from(args).is_ok(), "{args:?} should parse");
        }
    }

    #[test]
    fn unknown_subcommand_is_rejected() {
        assert!(Cli::try_parse_from(["sour", "bogus"]).is_err());
    }
}
