//! View layer. Parses arguments with clap and delegates to the feature layer.
//! No domain logic lives here.

pub mod doctor;
pub mod exec;
pub mod image;
pub mod info;
pub mod logs;
pub mod policy;
pub mod router;
pub mod run;
pub mod setup;
pub mod storage;
pub mod volume;

use std::fmt::Display;
use std::process::ExitCode;

/// Converts a command result into an exit code, printing a one-line error on failure.
pub(crate) fn report<E: Display>(result: Result<(), E>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sour: {error}");
            ExitCode::FAILURE
        }
    }
}
