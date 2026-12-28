//! View layer. Parses arguments with clap and delegates to the feature layer.
//! No domain logic lives here.

pub mod doctor;
pub mod image;
pub mod policy;
pub mod router;
pub mod run;

use std::process::ExitCode;

use crate::feature::stub::NotImplemented;

/// Converts a command result into an exit code, printing a one-line error on failure.
pub(crate) fn report(result: Result<(), NotImplemented>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("sour: {error}");
            ExitCode::FAILURE
        }
    }
}
