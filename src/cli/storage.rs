use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Args, Subcommand};

use crate::cli::report;
use crate::feature::data_dir::data_dir;
use crate::feature::storage::{self, StorageError};

#[derive(Args)]
pub struct StorageArgs {
    #[command(subcommand)]
    command: StorageCommand,
}

#[derive(Subcommand)]
enum StorageCommand {
    /// Keep images, VMs and volumes in a directory, such as one on an external drive. Nothing
    /// already stored is moved.
    Set { directory: PathBuf },
    /// Show where images, VMs and volumes are kept.
    Show,
    /// Go back to the default locations.
    Reset,
    /// Used by the build script: print the saved `TART_HOME`, or nothing.
    #[command(hide = true)]
    TartHome,
}

pub fn run(args: StorageArgs) -> ExitCode {
    report(execute(args.command))
}

fn execute(command: StorageCommand) -> Result<(), StorageError> {
    let data_dir = data_dir().ok_or(StorageError::NoHome)?;
    match command {
        StorageCommand::Set { directory } => {
            let storage = storage::set(&data_dir, &directory)?;
            println!(
                "Images, VMs and volumes are now kept in {}",
                storage.root().display()
            );
            println!("Nothing was moved. Build an image there with: sour image build");
        }
        StorageCommand::Show => show(&data_dir)?,
        StorageCommand::Reset => {
            storage::reset(&data_dir)?;
            println!("Using the default locations.");
        }
        StorageCommand::TartHome => {
            if let Some(storage) = storage::available(&data_dir)? {
                println!("{}", storage.tart_home().display());
            }
        }
    }
    Ok(())
}

fn show(data_dir: &Path) -> Result<(), StorageError> {
    match storage::available(data_dir)? {
        Some(storage) => println!("{}", storage.root().display()),
        None => println!(
            "default: Tart's own directory (TART_HOME or ~/.tart), volumes in {}",
            data_dir.join("volumes").display()
        ),
    }
    Ok(())
}
