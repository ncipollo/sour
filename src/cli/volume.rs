use std::process::ExitCode;

use clap::{Args, Subcommand};

use crate::cli::report;
use crate::feature::volume::{self, Size, VolumeError, VolumeInfo, VolumeName};

#[derive(Args)]
pub struct VolumeArgs {
    #[command(subcommand)]
    command: VolumeCommand,
}

#[derive(Subcommand)]
enum VolumeCommand {
    /// Create an empty volume.
    Create {
        name: VolumeName,
        /// The most it can hold, such as 500M, 50G or 1T. The host only gives up what is written.
        #[arg(long)]
        size: Size,
    },
    /// List the volumes.
    List,
    /// Delete a volume and everything on it.
    Delete {
        name: VolumeName,
        /// Delete without asking.
        #[arg(long)]
        yes: bool,
    },
}

pub fn run(args: VolumeArgs) -> ExitCode {
    match args.command {
        VolumeCommand::Create { name, size } => report(volume::create(&name, size)),
        VolumeCommand::List => report(list()),
        VolumeCommand::Delete { name, yes } => report(volume::delete(&name, yes)),
    }
}

fn list() -> Result<(), VolumeError> {
    print!("{}", table(&volume::list()?));
    Ok(())
}

fn table(volumes: &[VolumeInfo]) -> String {
    let width = volumes.iter().map(|v| v.name.as_str().len()).max();
    let width = width.unwrap_or(0).max("NAME".len());
    let mut table = format!(
        "{:<width$}  {:>6}  {:>9}  STATE\n",
        "NAME", "SIZE", "ON DISK"
    );
    for volume in volumes {
        let size = volume
            .size
            .map_or_else(|| "?".to_owned(), |s| s.to_string());
        let used = format!("{} MB", volume.used.div_ceil(1 << 20));
        let state = if volume.in_use { "in use" } else { "free" };
        table.push_str(&format!(
            "{:<width$}  {size:>6}  {used:>9}  {state}\n",
            volume.name.as_str()
        ));
    }
    table
}
