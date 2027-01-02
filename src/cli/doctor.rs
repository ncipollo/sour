use std::process::ExitCode;

use clap::Args;

use crate::feature::command::SystemRunner;
use crate::feature::data_dir::data_dir;
use crate::feature::doctor::{self, Context, Images, Platform, Status};

#[derive(Args)]
pub struct DoctorArgs {
    /// The golden image to look for [default: `[run] image` of ./sour.toml, else sour-golden-base].
    #[arg(long)]
    image: Option<String>,
}

pub fn run(args: DoctorArgs) -> ExitCode {
    let images = Images::choose(args.image);
    let context = Context {
        runner: &SystemRunner,
        platform: Platform::current(),
        data_dir: data_dir(),
        image: images.run.clone(),
    };
    let results = doctor::check_config(&context, &images);
    for result in &results {
        println!("{result}");
    }
    if results.iter().any(|result| result.status == Status::Fail) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
