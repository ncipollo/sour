use std::process::ExitCode;

use crate::cli::report;
use crate::feature::command::SystemRunner;
use crate::feature::data_dir::data_dir;
use crate::feature::doctor::{Context, DEFAULT_IMAGE, Platform};
use crate::feature::setup;

pub fn run() -> ExitCode {
    report(setup::run(&Context {
        runner: &SystemRunner,
        platform: Platform::current(),
        data_dir: data_dir(),
        image: DEFAULT_IMAGE.to_owned(),
    }))
}
