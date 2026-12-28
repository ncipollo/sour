use std::process::ExitCode;

use clap::Args;

use crate::cli::report;
use crate::feature::stub;

#[derive(Args)]
pub struct DoctorArgs {}

pub fn run(_args: DoctorArgs) -> ExitCode {
    report(stub::not_implemented("doctor"))
}
