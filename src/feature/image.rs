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

use crate::feature::config::{Config, ConfigError};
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
    pub definition: Option<DefinitionSource>,
    /// Use the cached copy of a repository the definition extends.
    pub offline: bool,
}

/// Where the definition of an image is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefinitionSource {
    /// A file in the image definition format: `--file`.
    File(PathBuf),
    /// The `image` section of a config.
    Config {
        path: PathBuf,
        /// Found in the working directory, not named. Without an `image` section it is not an
        /// error: the default image is built.
        implicit: bool,
    },
}

impl DefinitionSource {
    /// The file, else the config that was named, else `sour.toml` in the working directory if
    /// nothing else says what to build (`other_options`: the flavor, version or name).
    pub fn choose(
        file: Option<PathBuf>,
        config: Option<PathBuf>,
        other_options: bool,
    ) -> Option<Self> {
        if let Some(file) = file {
            return Some(Self::File(file));
        }
        if let Some(path) = config {
            return Some(Self::Config {
                path,
                implicit: false,
            });
        }
        let path = Config::default_path().filter(|_| !other_options)?;
        Some(Self::Config {
            path,
            implicit: true,
        })
    }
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

    /// Takes the name and upstream from the definition, which is checked in full here so that a
    /// mistake in it shows before anything is downloaded.
    fn resolve(&self, data_dir: Option<&Path>) -> Result<Vec<String>, ImageError> {
        let Some(source) = &self.definition else {
            return Ok(self.script_args());
        };
        let shared = Shared {
            data_dir,
            refresh: Refresh::offline(self.offline),
            commit: None,
            base: None,
        };
        let Some((definition, option, path)) = load_source(source, &shared)? else {
            return Ok(self.script_args());
        };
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
        args.extend([option.to_owned(), path.to_owned()]);
        if let Some(checkout) = &definition.checkout {
            eprintln!("sour: using {}", checkout.describe());
            // So that the install step reads what was read here.
            args.extend(["--base-commit".to_owned(), checkout.commit().to_owned()]);
        }
        Ok(args)
    }
}

/// The definition, the build script's option that names where it came from, and the path. `None`
/// for a config that was not named and has no image.
fn load_source<'a>(
    source: &'a DefinitionSource,
    shared: &Shared,
) -> Result<Option<(Definition, &'static str, &'a Path)>, ImageError> {
    match source {
        DefinitionSource::File(path) => {
            let definition = Definition::load(path, shared)?;
            Ok(Some((definition, "--definition", path)))
        }
        DefinitionSource::Config { path, implicit } => {
            match Definition::load_config(path, shared)? {
                Some(definition) => Ok(Some((definition, "--config", path))),
                None if *implicit => Ok(None),
                None => Err(no_image(path)),
            }
        }
    }
}

fn no_image(path: &Path) -> ImageError {
    ImageError::Config(ConfigError::NoSection {
        path: path.to_owned(),
        name: "image",
    })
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
            definition: Some(DefinitionSource::File(file.clone())),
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

    fn config(body: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("sour.toml");
        std::fs::write(&file, format!("version = 1\n{body}")).unwrap();
        (dir, file)
    }

    fn from_config(path: &Path, implicit: bool) -> BuildOptions {
        BuildOptions {
            definition: Some(DefinitionSource::Config {
                path: path.to_owned(),
                implicit,
            }),
            ..BuildOptions::default()
        }
    }

    #[test]
    fn a_config_names_the_image_and_its_upstream() {
        let (_dir, file) = config("[image]\nname = 'dev'\nos = 'tahoe'\n");
        let args = from_config(&file, false).resolve(None).unwrap();
        assert_eq!(
            args,
            [
                "--flavor",
                "base",
                "--os",
                "tahoe",
                "--name",
                "dev",
                "--config",
                file.to_str().unwrap()
            ]
        );
    }

    #[test]
    fn a_config_without_an_image_is_an_error_only_when_it_was_named() {
        let (_dir, file) = config("[policy]\n");
        let error = from_config(&file, false).resolve(None).unwrap_err();
        assert!(error.to_string().contains("no `image` section"), "{error}");
        assert_eq!(
            from_config(&file, true).resolve(None).unwrap(),
            BuildOptions::default().script_args()
        );
    }

    #[test]
    fn the_source_is_the_file_then_the_config_then_sour_toml() {
        let named = |path: &str| Some(PathBuf::from(path));
        let file = DefinitionSource::choose(named("i.toml"), None, false);
        assert_eq!(file, Some(DefinitionSource::File("i.toml".into())));
        let config = DefinitionSource::choose(None, named("c.toml"), false);
        assert_eq!(
            config,
            Some(DefinitionSource::Config {
                path: "c.toml".into(),
                implicit: false
            })
        );
        // Options say what to build, so `sour.toml` is not looked for.
        assert_eq!(DefinitionSource::choose(None, None, true), None);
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
