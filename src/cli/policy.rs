use std::path::PathBuf;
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
    Check(CheckArgs),
}

#[derive(Args)]
struct CheckArgs {
    /// The policy file.
    file: PathBuf,
    /// Also print whether this destination is allowed, as host or host:port (default 443).
    #[arg(long)]
    host: Option<String>,
    /// Ask about this method. Without it: whether any method could be allowed.
    #[arg(long, requires = "host")]
    method: Option<String>,
    /// Ask about this URL path. Without it: whether any path could be allowed.
    #[arg(long, requires = "host")]
    path: Option<String>,
}

pub fn run(args: PolicyArgs) -> ExitCode {
    match args.command {
        PolicyCommand::Check(args) => report(check(&args)),
    }
}

fn check(args: &CheckArgs) -> Result<(), PolicyError> {
    let compiled = policy::compile(&policy::load(&args.file)?)?;
    let Some(host) = &args.host else {
        println!(
            "policy is valid ({} allow rules, {} deny rules, {} inject rules)",
            compiled.allow.len(),
            compiled.deny.len(),
            compiled.inject.len()
        );
        return Ok(());
    };
    let allowed = compiled.matching_rule(&args.access(host)?).is_some();
    println!("{}", if allowed { "allow" } else { "deny" });
    Ok(())
}

impl CheckArgs {
    fn access(&self, host: &str) -> Result<Access, PolicyError> {
        let target: Target = host.parse()?;
        let mut access = Access::new(&target.host, target.port);
        if let Some(method) = &self.method {
            access = access.with_method(method)?;
        }
        if let Some(path) = &self.path {
            access = access.with_path(path);
        }
        Ok(access)
    }
}
