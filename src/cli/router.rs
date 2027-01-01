use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::cli::doctor::{self, DoctorArgs};
use crate::cli::exec::{self, ExecArgs};
use crate::cli::image::{self, ImageArgs};
use crate::cli::info::{self, InfoArgs};
use crate::cli::logs::{self, LogsArgs};
use crate::cli::policy::{self, PolicyArgs};
use crate::cli::report;
use crate::cli::run::{self, RunArgs};
use crate::cli::setup;
use crate::cli::storage::{self, StorageArgs};
use crate::cli::volume::{self, VolumeArgs};
use crate::feature::data_dir::{self, Migration, data_dir};
use crate::feature::storage as locations;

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
    /// Run a command in a running sour VM.
    Exec(ExecArgs),
    /// Install or upgrade the tools sour needs.
    Setup,
    /// Check that the host prerequisites are installed.
    Doctor(DoctorArgs),
    /// Manage the golden VM image.
    Image(ImageArgs),
    /// Manage disk volumes that outlive runs.
    Volume(VolumeArgs),
    /// Choose where images, VMs and volumes are kept.
    Storage(StorageArgs),
    /// Work with network policy files.
    Policy(PolicyArgs),
    /// Ask what the proxy allowed and denied, from the request database.
    Logs(LogsArgs),
    /// Print documentation for agents: how to set up and use sour.
    #[command(visible_alias = "instructions")]
    Info(InfoArgs),
}

/// Parses command-line arguments and runs the requested command.
pub fn run() -> ExitCode {
    route(Cli::parse())
}

fn route(cli: Cli) -> ExitCode {
    match data_dir::migrate() {
        Ok(Migration::BothExist(old)) => eprintln!(
            "sour: ignoring {}, because ~/.sour exists; move anything you need from it",
            old.display()
        ),
        Ok(_) => {}
        Err(error) => return report(Err::<(), _>(error)),
    }
    if cli.command.uses_storage() {
        // SAFETY: nothing has started a thread yet.
        let activated = unsafe { locations::activate(data_dir().as_deref()) };
        if activated.is_err() {
            return report(activated);
        }
    }
    dispatch(cli.command)
}

fn dispatch(command: Command) -> ExitCode {
    match command {
        Command::Run(args) => run::run(args),
        Command::Exec(args) => exec::run(args),
        Command::Setup => setup::run(),
        Command::Doctor(args) => doctor::run(args),
        Command::Image(args) => image::run(args),
        Command::Volume(args) => volume::run(args),
        Command::Storage(args) => storage::run(args),
        Command::Policy(args) => policy::run(args),
        Command::Logs(args) => logs::run(args),
        Command::Info(args) => info::run(args),
    }
}

impl Command {
    /// Whether it touches images, VMs or volumes, and so needs the storage location.
    fn uses_storage(&self) -> bool {
        matches!(
            self,
            Self::Run(_)
                | Self::Exec(_)
                | Self::Setup
                | Self::Doctor(_)
                | Self::Image(_)
                | Self::Volume(_)
        )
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
            &["sour", "run"],
            &["sour", "run", "team/sour.toml", "--headless"],
            &["sour", "image", "build", "team/sour.toml", "--yes"],
            &["sour", "image", "build", "--file", "image.toml"],
            &["sour", "image", "build", "--flavor", "xcode"],
            &["sour", "exec", "--", "ls"],
            &["sour", "exec", "-i", "sour-run-1-aa", "--", "pbcopy"],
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
            &["sour", "storage", "set", "/Volumes/drive/sour"],
            &["sour", "storage", "show"],
            &["sour", "storage", "reset"],
            &["sour", "logs", "runs", "--image", "base", "--json"],
            &[
                "sour",
                "logs",
                "summary",
                "--outcome",
                "denied",
                "--host",
                "*.github.com",
            ],
            &[
                "sour",
                "logs",
                "search",
                "--run",
                "sour-run-1-2",
                "--path",
                "/v1/*",
                "--limit",
                "5",
            ],
            &["sour", "info"],
            &["sour", "info", "run"],
            &["sour", "instructions"],
        ] {
            assert!(Cli::try_parse_from(args).is_ok(), "{args:?} should parse");
        }
    }

    #[test]
    fn a_config_and_a_single_file_cannot_both_be_given() {
        for args in [
            &["sour", "run", "sour.toml", "--policy", "policy.toml"][..],
            &[
                "sour",
                "image",
                "build",
                "sour.toml",
                "--file",
                "image.toml",
            ],
            &["sour", "image", "build", "sour.toml", "--flavor", "xcode"],
        ] {
            assert!(
                Cli::try_parse_from(args).is_err(),
                "{args:?} should not parse"
            );
        }
    }

    #[test]
    fn unknown_subcommand_is_rejected() {
        assert!(Cli::try_parse_from(["sour", "bogus"]).is_err());
    }
}
