use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;

use crate::cli::report;
use crate::feature::doctor::DEFAULT_IMAGE;
use crate::feature::run::{self, RunRequest};

#[derive(Args)]
pub struct RunArgs {
    /// The network policy file.
    #[arg(long)]
    policy: PathBuf,
    /// The golden image to clone.
    #[arg(long, default_value = DEFAULT_IMAGE)]
    image: String,
    /// Run the VM without a window.
    #[arg(long)]
    headless: bool,
    /// Do not delete the VM afterwards, for debugging.
    #[arg(long)]
    keep_vm: bool,
    /// Delete VMs left over from crashed runs before starting.
    #[arg(long)]
    remove_leftovers: bool,
}

pub fn run(args: RunArgs) -> ExitCode {
    report(run::run(&RunRequest {
        policy: args.policy,
        image: args.image,
        headless: args.headless,
        keep_vm: args.keep_vm,
        remove_leftovers: args.remove_leftovers,
    }))
}
