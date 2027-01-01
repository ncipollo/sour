//! The top-level config, `sour.toml`: the image and the policy in one file.
//!
//! Each section names a file in the format the command already reads, holds the same settings
//! inline, or does both. With both, what is written inline goes on top of the file.

mod error;
mod section;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use toml::Value;

use crate::feature::image::{Definition, ImageError, Shared};
use crate::feature::policy::{self, Loaded, PolicyError};
use crate::feature::repo::Refresh;

pub use error::ConfigError;
pub use section::Section;

const VERSION: i64 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    #[serde(rename = "version")]
    _version: i64,
    policy: Option<Value>,
    image: Option<Value>,
}

#[derive(Debug)]
pub struct Config {
    /// Where the config is, so that relative paths and what policy files include can be found.
    path: PathBuf,
    policy: Option<Section>,
    image: Option<Section>,
}

impl Config {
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
        let section = |name: &str, value: Option<Value>| {
            value.map(|value| Section::parse(name, value)).transpose()
        };
        Ok(Self {
            path: path.to_owned(),
            policy: section("policy", raw.policy)?,
            image: section("image", raw.image)?,
        })
    }

    fn folder(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new(""))
    }

    pub fn policy_section(&self) -> Option<&Section> {
        self.policy.as_ref()
    }

    pub fn image_section(&self) -> Option<&Section> {
        self.image.as_ref()
    }

    /// The policy, with the policy it extends merged in. `None` without a `policy` section.
    pub fn policy(
        &self,
        data_dir: Option<&Path>,
        refresh: Refresh,
    ) -> Result<Option<Loaded>, PolicyError> {
        let Some(section) = &self.policy else {
            return Ok(None);
        };
        let inline = policy::from_table(section.inline(), &self.path)?;
        let local = match section.file() {
            Some(file) => policy::layer(policy::load(&self.folder().join(file))?, inline),
            None => inline,
        };
        policy::extend(local, data_dir, refresh).map(Some)
    }

    /// The image definition. `None` without an `image` section.
    pub fn image(&self, shared: &Shared) -> Result<Option<Definition>, ImageError> {
        let Some(section) = &self.image else {
            return Ok(None);
        };
        let file = section.file().map(PathBuf::as_path);
        Definition::load_section(self.folder(), file, section.inline(), shared).map(Some)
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
