use std::process::ExitCode;

use clap::Args;

use crate::feature::command::SystemRunner;
use crate::feature::data_dir::data_dir;
use crate::feature::doctor::{self, Context, DEFAULT_IMAGE, Platform, Status};

#[derive(Args)]
pub struct DoctorArgs {
    /// The golden image to look for.
    #[arg(long, default_value = DEFAULT_IMAGE)]
    image: String,
}

pub fn run(args: DoctorArgs) -> ExitCode {
    let results = doctor::check_all(&Context {
        runner: &SystemRunner,
        platform: Platform::current(),
        data_dir: data_dir(),
        image: args.image,
    });
    for result in &results {
        println!("{result}");
    }
    if results.iter().any(|result| result.status == Status::Fail) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
