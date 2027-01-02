//! Prerequisite checks, shared by `sour doctor` and the commands that need them.

mod ca;
mod image;
mod platform;
mod report;
mod tools;

use std::path::PathBuf;

use crate::feature::command::CommandRunner;
use crate::feature::config::Config;

pub use platform::Platform;
pub use report::{CheckResult, PreflightError, Status};

/// The golden image used when none is named.
pub const DEFAULT_IMAGE: &str = "sour-golden-base";

/// What `sour doctor` looks for: the image a run would clone, and the image the config builds.
pub struct Images {
    pub run: String,
    /// The `image` section's own name, when it differs from `run`.
    pub built: Option<String>,
    /// Why `sour.toml` could not be read.
    pub config_error: Option<String>,
}

impl Images {
    /// `--image`, else what `sour.toml` in the working directory says, else the default.
    pub fn choose(flag: Option<String>) -> Self {
        let config = Config::default_path().map(|path| Config::load(&path));
        let (config, config_error) = match config {
            Some(Ok(config)) => (Some(config), None),
            Some(Err(error)) => (None, Some(error.to_string())),
            None => (None, None),
        };
        let run = flag
            .or_else(|| config.as_ref()?.run_image().map(str::to_owned))
            .unwrap_or_else(|| DEFAULT_IMAGE.to_owned());
        let built = config
            .as_ref()
            .and_then(Config::declared_image_name)
            .filter(|name| *name != run)
            .map(str::to_owned);
        Self {
            run,
            built,
            config_error,
        }
    }
}

/// Everything the checks look at.
pub struct Context<'a> {
    pub runner: &'a dyn CommandRunner,
    pub platform: Platform,
    pub data_dir: Option<PathBuf>,
    pub image: String,
}

/// Runs every check, for `sour doctor`.
pub fn check_all(context: &Context) -> Vec<CheckResult> {
    vec![
        platform::check(&context.platform),
        tools::tart(context.runner),
        tools::mitmdump(context.runner, context.data_dir.as_deref()),
        image::golden_image(context.runner, &context.image),
        ca::check(context.data_dir.as_deref()),
        image::running_vms(context.runner),
        tools::git(context.runner),
    ]
}

/// The checks of `sour doctor`, plus the config's own: that it reads, and that the image it
/// builds exists.
pub fn check_config(context: &Context, images: &Images) -> Vec<CheckResult> {
    let mut results = check_all(context);
    if let Some(error) = &images.config_error {
        results.push(CheckResult::warn("config", error.clone(), "fix sour.toml"));
    }
    if let Some(built) = &images.built {
        results.push(image::built_image(context.runner, built));
    }
    results
}

/// Aborts `sour setup` before it installs anything on a host that cannot run `sour`.
pub fn require_supported_host(platform: &Platform) -> Result<(), PreflightError> {
    report::require(vec![platform::check(platform)])
}

/// Aborts `sour run` early when a required check fails.
pub fn require_for_run(context: &Context) -> Result<(), PreflightError> {
    report::require(check_all(context))
}

/// Aborts `sour image build` early. The golden image is what it is about to create.
pub fn require_for_image_build(context: &Context) -> Result<(), PreflightError> {
    report::require(vec![
        platform::check(&context.platform),
        tools::tart(context.runner),
        tools::mitmdump(context.runner, context.data_dir.as_deref()),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::command::fake::FakeRunner;

    fn context(runner: &FakeRunner) -> Context<'_> {
        Context {
            runner,
            platform: Platform::new("macos", "aarch64"),
            data_dir: None,
            image: DEFAULT_IMAGE.to_owned(),
        }
    }

    fn installed_tools() -> FakeRunner {
        FakeRunner::default()
            .succeeds("tart --version", "2.43.0\n")
            .succeeds("mitmdump --version", "Mitmproxy: 12.3.2 binary\n")
            .succeeds("mitmdump -n *", "")
            .succeeds("tart list --format json", "[]")
    }

    #[test]
    fn image_build_does_not_need_the_golden_image() {
        let runner = installed_tools();
        assert!(require_for_image_build(&context(&runner)).is_ok());
        let error = require_for_run(&context(&runner)).unwrap_err().to_string();
        assert!(error.contains("sour image build"), "{error}");
    }

    #[test]
    fn missing_tools_abort_with_the_doctor_messages() {
        let runner = FakeRunner::default();
        let error = require_for_image_build(&context(&runner)).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("tart") && message.contains("mitmdump"));
    }
}
