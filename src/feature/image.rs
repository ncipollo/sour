//! The golden image that each run clones.
//!
//! `scripts/build-image.sh` does the building. It calls back into `sour` for the two things a
//! script cannot do: creating the proxy CA and booting the VM on the virtual network.

mod boot;
mod ca;
mod error;
#[cfg(test)]
mod script_tests;

use std::env;
use std::process::Command;

use crate::feature::doctor::{self, Context};
use crate::feature::interrupt;

pub use boot::boot;
pub use ca::ensure_ca;
pub use error::ImageError;

const SCRIPT: &str = include_str!("../../scripts/build-image.sh");

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Flavor {
    #[default]
    Base,
    Xcode,
}

impl Flavor {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Base => "base",
            Self::Xcode => "xcode",
        }
    }
}

/// The macOS version of the upstream image.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Os {
    Sonoma,
    Sequoia,
    Tahoe,
    #[default]
    GoldenGate,
}

impl Os {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Sonoma => "sonoma",
            Self::Sequoia => "sequoia",
            Self::Tahoe => "tahoe",
            Self::GoldenGate => "golden-gate",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct BuildOptions {
    pub flavor: Flavor,
    pub os: Os,
    /// The local name; the script picks one for the version and flavor when absent.
    pub name: Option<String>,
    /// Replace an existing image without asking.
    pub assume_yes: bool,
}

impl BuildOptions {
    fn script_args(&self) -> Vec<String> {
        let mut args = ["--flavor", self.flavor.as_str(), "--os", self.os.as_str()]
            .map(str::to_owned)
            .to_vec();
        if let Some(name) = &self.name {
            args.extend(["--name".to_owned(), name.clone()]);
        }
        if self.assume_yes {
            args.push("--yes".to_owned());
        }
        args
    }
}

/// Runs the prerequisite checks and then the build script.
pub fn build(context: &Context, options: &BuildOptions) -> Result<(), ImageError> {
    doctor::require_for_image_build(context)?;
    let sour = env::current_exe().map_err(ImageError::Start)?;
    let mut script = Command::new("bash");
    script
        // Passed as an argument, so the script's standard input stays the user's.
        .args(["-c", SCRIPT, "build-image.sh"])
        .args(options.script_args())
        .env("SOUR_BIN", sour);
    let status = interrupt::run_script(&mut script).map_err(ImageError::Start)?;
    if status.success() {
        Ok(())
    } else {
        Err(ImageError::Script(status))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_become_script_arguments() {
        assert_eq!(
            BuildOptions::default().script_args(),
            ["--flavor", "base", "--os", "golden-gate"]
        );
        let options = BuildOptions {
            flavor: Flavor::Xcode,
            os: Os::Tahoe,
            name: Some("mine".to_owned()),
            assume_yes: true,
        };
        assert_eq!(
            options.script_args(),
            [
                "--flavor", "xcode", "--os", "tahoe", "--name", "mine", "--yes"
            ]
        );
    }
}
