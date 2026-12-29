use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};

use crate::cli::report;
use crate::feature::policy::{self, PolicyError, Target};

#[derive(Args)]
pub struct PolicyArgs {
    #[command(subcommand)]
    command: PolicyCommand,
}

#[derive(Subcommand)]
enum PolicyCommand {
    /// Check a network policy file.
    Check {
        /// The policy file.
        file: PathBuf,
        /// Also print whether this destination is allowed, as host or host:port (default 443).
        #[arg(long)]
        host: Option<String>,
    },
}

pub fn run(args: PolicyArgs) -> ExitCode {
    match args.command {
        PolicyCommand::Check { file, host } => report(check(&file, host.as_deref())),
    }
}

fn check(file: &Path, host: Option<&str>) -> Result<(), PolicyError> {
    let compiled = policy::compile(&policy::load(file)?)?;
    let Some(host) = host else {
        println!(
            "policy is valid ({} allow rules, {} deny rules, {} inject rules)",
            compiled.allow.len(),
            compiled.deny.len(),
            compiled.inject.len()
        );
        return Ok(());
    };
    let target: Target = host.parse()?;
    let allowed = compiled.matching_rule(&target.host, target.port).is_some();
    println!("{}", if allowed { "allow" } else { "deny" });
    Ok(())
}
