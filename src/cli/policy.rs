use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};

use crate::cli::report;
use crate::feature::policy::{self, Access, PolicyError, Target};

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
        /// Ask about this method. Without it: whether any method could be allowed.
        #[arg(long, requires = "host")]
        method: Option<String>,
    },
}

pub fn run(args: PolicyArgs) -> ExitCode {
    match args.command {
        PolicyCommand::Check { file, host, method } => {
            report(check(&file, host.as_deref(), method.as_deref()))
        }
    }
}

fn check(file: &Path, host: Option<&str>, method: Option<&str>) -> Result<(), PolicyError> {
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
    let mut access = Access::new(&target.host, target.port);
    if let Some(method) = method {
        access = access.with_method(method)?;
    }
    let allowed = compiled.matching_rule(&access).is_some();
    println!("{}", if allowed { "allow" } else { "deny" });
    Ok(())
}
