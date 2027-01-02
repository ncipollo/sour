//! The top-level config, `sour.toml`: the image and the policy in one file.
//!
//! Each section names a file in the format the command already reads, holds the same settings
//! inline, or does both. With both, what is written inline goes on top of the file.
//!
//! A top-level `extends` names a repository that both sections build on, using the policy and the
//! image definition its `sour.toml` names. The repository is checked out once, by [`Config::checkout`],
//! so that both sides use the same commit. A section with an `extends` of its own uses that instead.

mod error;
mod run_section;
mod section;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use toml::{Table, Value};

use crate::feature::image::{Definition, ImageError, Shared};
use crate::feature::policy::{self, Loaded, Policy, PolicyError};
use crate::feature::repo::{Checkout, GitRunner, Reference, Refresh, Repos};

pub use error::ConfigError;
pub use run_section::RunSettings;
pub use section::Section;

const VERSION: i64 = 1;

/// What a command looks for in the working directory when it is given no path.
pub const FILE_NAME: &str = "sour.toml";

/// What a command reads: a file in its own format, or a config with a section for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    File(PathBuf),
    Config(PathBuf),
}

impl Input {
    pub fn path(&self) -> &Path {
        match self {
            Self::File(path) | Self::Config(path) => path,
        }
    }

    /// The file the user named, else the config they named, else `sour.toml` in the working
    /// directory.
    pub fn choose(file: Option<PathBuf>, config: Option<PathBuf>) -> Result<Self, ConfigError> {
        match file {
            Some(file) => Ok(Self::File(file)),
            None => Config::locate(config).map(Self::Config),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    #[serde(rename = "version")]
    _version: i64,
    extends: Option<Reference>,
    #[serde(default)]
    extends_secrets: bool,
    policy: Option<Value>,
    image: Option<Value>,
    run: Option<Value>,
}

#[derive(Debug)]
pub struct Config {
    /// Where the config is, so that relative paths and what policy files include can be found.
    path: PathBuf,
    extends: Option<Reference>,
    /// Lets the repository's policy have `[[inject]]` rules.
    extends_secrets: bool,
    policy: Option<Section>,
    image: Option<Section>,
    /// Never taken from the repository `extends` names.
    run: RunSettings,
}

impl Config {
    /// `path`, or else `sour.toml` in the working directory, which has to be there.
    pub fn locate(path: Option<PathBuf>) -> Result<PathBuf, ConfigError> {
        match path {
            Some(path) => Ok(path),
            None => Self::default_path().ok_or(ConfigError::NotFound),
        }
    }

    /// `sour.toml` in the working directory, if it is there.
    pub fn default_path() -> Option<PathBuf> {
        let path = PathBuf::from(FILE_NAME);
        path.is_file().then_some(path)
    }

    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_owned(),
            source,
        })?;
        Self::parse(&text, path)
    }

    /// `path` is where the text came from.
    pub fn parse(text: &str, path: &Path) -> Result<Self, ConfigError> {
        let raw = read_raw(text)?;
        if raw.extends_secrets && raw.extends.is_none() {
            return Err(ConfigError::Invalid(
                "`extends_secrets` needs `extends`".to_owned(),
            ));
        }
        let section = |name: &str, value: Option<Value>| {
            value.map(|value| Section::parse(name, value)).transpose()
        };
        Ok(Self {
            path: path.to_owned(),
            extends: raw.extends,
            extends_secrets: raw.extends_secrets,
            policy: section("policy", raw.policy)?,
            image: section("image", raw.image)?,
            run: raw
                .run
                .map(RunSettings::parse)
                .transpose()?
                .unwrap_or_default(),
        })
    }

    fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new(""))
    }

    pub fn policy_section(&self) -> Option<&Section> {
        self.policy.as_ref()
    }

    /// The image that `[run] image` names, for a run that is not given `--image`.
    pub fn run_image(&self) -> Option<&str> {
        self.run.image()
    }

    /// The name the `image` section itself gives the image it builds, if it does. A name that
    /// comes from a file or from `extends` is not read.
    pub fn declared_image_name(&self) -> Option<&str> {
        self.image.as_ref()?.inline().get("name")?.as_str()
    }

    pub fn image_section(&self) -> Option<&Section> {
        self.image.as_ref()
    }

    /// The repository that `extends` names, checked out. `commit` pins it, to read again what an
    /// earlier step read. `None` without `extends`.
    pub fn checkout(
        &self,
        data_dir: Option<&Path>,
        refresh: Refresh,
        commit: Option<&str>,
    ) -> Result<Option<Checkout>, ConfigError> {
        let Some(reference) = &self.extends else {
            return Ok(None);
        };
        let data_dir = data_dir.ok_or(ConfigError::NoHome)?;
        let pinned = commit.map(|commit| reference.pinned(commit));
        let reference = pinned.as_ref().unwrap_or(reference);
        let checkout = Repos::new(&GitRunner, data_dir).checkout(reference, refresh)?;
        Ok(Some(checkout))
    }

    /// The policy, with the policy it extends merged in. `base` is what [`checkout`] returned. It
    /// is skipped if the repository has no policy. `None` if there is nothing to use: no `policy`
    /// section, and no base policy.
    ///
    /// [`checkout`]: Config::checkout
    pub fn policy(
        &self,
        base: Option<&Checkout>,
        data_dir: Option<&Path>,
        refresh: Refresh,
    ) -> Result<Option<Loaded>, PolicyError> {
        let base = match base {
            Some(base) if base.has_policy()? => Some(base),
            _ => None,
        };
        if self.policy.is_none() && base.is_none() {
            return Ok(None);
        }
        let mut local = self.local_policy()?;
        if local.extends.is_none() {
            local.extends_secrets |= self.extends_secrets;
        }
        policy::extend(local, base, data_dir, refresh).map(Some)
    }

    /// The files on this machine that [`policy`] reads: this config, the policy file its section
    /// names, and what that includes. Nothing from a repository, which changes only on a refresh.
    ///
    /// [`policy`]: Config::policy
    pub fn policy_files(&self) -> Vec<PathBuf> {
        let mut files = vec![self.path.clone()];
        let Some(section) = &self.policy else {
            return files;
        };
        if let Some(file) = section.file() {
            let file = self.folder().join(file);
            files.extend(policy::included_files(&file));
            files.push(file);
        }
        files
    }

    /// What the `policy` section says, with no repository applied.
    fn local_policy(&self) -> Result<Policy, PolicyError> {
        let Some(section) = &self.policy else {
            return policy::from_table(&toml::Table::new(), &self.path);
        };
        let inline = policy::from_table(section.inline(), &self.path)?;
        Ok(match section.file() {
            Some(file) => policy::layer(policy::load(&self.folder().join(file))?, inline),
            None => inline,
        })
    }

    /// The image definition. `shared.base` is what [`checkout`] returned. It is skipped if the
    /// repository has no image definition. `None` if there is nothing to use: no `image` section,
    /// and no base definition.
    ///
    /// [`checkout`]: Config::checkout
    pub fn image(&self, shared: &Shared) -> Result<Option<Definition>, ImageError> {
        let base = match shared.base {
            Some(base) if base.has_image()? => Some(base),
            _ => None,
        };
        if self.image.is_none() && base.is_none() {
            return Ok(None);
        }
        let shared = Shared {
            base,
            data_dir: shared.data_dir,
            refresh: shared.refresh,
            // A pinned commit belongs to the repository that `extends` names.
            commit: shared.commit.filter(|_| self.extends.is_none()),
        };
        let none = (None, Table::new());
        let (file, inline) = match &self.image {
            Some(section) => (section.file().map(PathBuf::as_path), section.inline()),
            None => (none.0, &none.1),
        };
        Definition::load_section(self.folder(), file, inline, &shared).map(Some)
    }
}

/// Checks the version before the strict parse, so that a newer file reports its version and not
/// its new keys.
fn read_raw(text: &str) -> Result<Raw, ConfigError> {
    let one_line = |error: toml::de::Error| {
        let start = error.span().map_or(0, |span| span.start);
        let line = text.bytes().take(start).filter(|&b| b == b'\n').count() + 1;
        ConfigError::Invalid(format!(
            "line {line}: {}",
            error.message().replace('\n', " ")
        ))
    };
    let table: toml::Table = toml::from_str(text).map_err(one_line)?;
    match table.get("version") {
        None => return Err(ConfigError::Invalid("missing `version`".to_owned())),
        Some(Value::Integer(VERSION)) => {}
        Some(other) => {
            let message = format!("unsupported version {other}; this build reads {VERSION}");
            return Err(ConfigError::Invalid(message));
        }
    }
    toml::from_str(text).map_err(one_line)
}
