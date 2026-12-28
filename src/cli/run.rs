use std::process::ExitCode;

use clap::Args;

use crate::cli::report;
use crate::feature::stub;

#[derive(Args)]
pub struct RunArgs {}

pub fn run(_args: RunArgs) -> ExitCode {
    report(stub::not_implemented("run"))
}
