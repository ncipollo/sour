//! The golden image that each run clones.
//!
//! `scripts/build-image.sh` does the building. It calls back into `sour` for the two things a
//! script cannot do: creating the proxy CA and booting the VM on the virtual network.

mod boot;
mod ca;
pub(crate) mod definition;
mod error;
mod install;
#[cfg(test)]
mod script_tests;

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::feature::doctor::{self, Context};
use crate::feature::interrupt;
use crate::feature::repo::Refresh;

pub use boot::boot;
pub use ca::ensure_ca;
pub use definition::{Definition, Shared};
pub use error::ImageError;
pub use install::install;

const SCRIPT: &str = include_str!("../../scripts/build-image.sh");

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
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
    /// What to install. It names the image and its upstream, in place of the fields above.
    pub definition: Option<PathBuf>,
    /// Use the cached copy of a repository the definition extends.
    pub offline: bool,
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

    /// Takes the name and upstream from the definition file, which is checked in full here so
    /// that a mistake in it shows before anything is downloaded.
    fn resolve(&self, data_dir: Option<&Path>) -> Result<Vec<String>, ImageError> {
        let Some(path) = &self.definition else {
            return Ok(self.script_args());
        };
        let shared = Shared {
            data_dir,
            refresh: Refresh::offline(self.offline),
            commit: None,
            base: None,
        };
        let definition = Definition::load(path, &shared)?;
        let resolved = Self {
            flavor: definition.flavor,
            os: definition.os,
            name: Some(definition.name),
            ..self.clone()
        };
        let path = path
            .to_str()
            .ok_or_else(|| ImageError::Definition("its path is not valid UTF-8".to_owned()))?;
        let mut args = resolved.script_args();
        args.extend(["--definition".to_owned(), path.to_owned()]);
        if let Some(checkout) = &definition.checkout {
            eprintln!("sour: using {}", checkout.describe());
            // So that the install step reads what was read here.
            args.extend(["--base-commit".to_owned(), checkout.commit().to_owned()]);
        }
        Ok(args)
    }
}

/// Runs the prerequisite checks and then the build script.
pub fn build(context: &Context, options: &BuildOptions) -> Result<(), ImageError> {
    let args = options.resolve(context.data_dir.as_deref())?;
    doctor::require_for_image_build(context)?;
    let sour = env::current_exe().map_err(ImageError::Start)?;
    let mut script = Command::new("bash");
    script
        // Passed as an argument, so the script's standard input stays the user's.
        .args(["-c", SCRIPT, "build-image.sh"])
        .args(args)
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
    fn a_definition_names_the_image_and_its_upstream() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("image.toml");
        std::fs::write(&file, "version = 1\nname = 'dev'\nflavor = 'xcode'").unwrap();
        let options = BuildOptions {
            definition: Some(file.clone()),
            ..BuildOptions::default()
        };
        assert_eq!(
            options.resolve(None).unwrap(),
            [
                "--flavor",
                "xcode",
                "--os",
                "golden-gate",
                "--name",
                "dev",
                "--definition",
                file.to_str().unwrap()
            ]
        );
    }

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
            definition: None,
            offline: false,
        };
        assert_eq!(
            options.script_args(),
            [
                "--flavor", "xcode", "--os", "tahoe", "--name", "mine", "--yes"
            ]
        );
    }
}
