use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;

use crate::cli::report;
use crate::feature::doctor::DEFAULT_IMAGE;
use crate::feature::repo::Refresh;
use crate::feature::run::{self, RunRequest, SaveRequest};
use crate::feature::volume::VolumeMount;

#[derive(Args)]
pub struct RunArgs {
    /// The network policy file.
    #[arg(long)]
    policy: PathBuf,
    /// The golden image to clone.
    #[arg(long, default_value = DEFAULT_IMAGE)]
    image: String,
    /// Attach a volume, mounted at /Volumes/<name>; add :ro to keep the VM from writing to it.
    /// Repeat for more.
    #[arg(long = "volume", value_name = "NAME[:ro]")]
    volumes: Vec<VolumeMount>,
    /// Run the VM without a window.
    #[arg(long)]
    headless: bool,
    /// Do not delete the VM afterwards, for debugging.
    #[arg(long)]
    keep_vm: bool,
    /// Delete VMs left over from crashed runs before starting.
    #[arg(long)]
    remove_leftovers: bool,
    /// Replace the image the run started from with the VM, once it is shut down from inside.
    #[arg(long, conflicts_with_all = ["save_as", "keep_vm"])]
    save: bool,
    /// Like --save, but write a new image of this name.
    #[arg(long, value_name = "NAME", conflicts_with = "keep_vm")]
    save_as: Option<String>,
    /// Use the cached copy of a repository the policy extends, without fetching.
    #[arg(long)]
    offline: bool,
}

pub fn run(args: RunArgs) -> ExitCode {
    let save = args.save.then_some(SaveRequest::Source);
    report(run::run(&RunRequest {
        policy: args.policy,
        refresh: Refresh::offline(args.offline),
        image: args.image,
        volumes: args.volumes,
        headless: args.headless,
        keep_vm: args.keep_vm,
        remove_leftovers: args.remove_leftovers,
        save: args.save_as.map(SaveRequest::New).or(save),
    }))
}
