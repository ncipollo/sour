//! `sour.toml`, at the root of a configuration repository.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

const VERSION: i64 = 1;

/// What a repository can offer.
#[derive(Debug, Clone, Copy)]
pub(super) enum Entry {
    Policy,
    Image,
}

impl Entry {
    pub(super) fn key(self) -> &'static str {
        match self {
            Self::Policy => "policy",
            Self::Image => "image",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    #[serde(rename = "version")]
    _version: i64,
    policy: Option<PathBuf>,
    image: Option<PathBuf>,
}

impl Manifest {
    pub(super) const FILE: &'static str = "sour.toml";

    /// The error is one line, saying what is wrong with the file.
    pub(super) fn load(file: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(file).map_err(|error| error.to_string())?;
        Self::parse(&text)
    }

    fn parse(text: &str) -> Result<Self, String> {
        let one_line = |error: toml::de::Error| error.message().replace('\n', " ");
        // Before the strict parse, so that a newer file reports its version, not its new keys.
        let table: toml::Table = toml::from_str(text).map_err(one_line)?;
        match table.get("version") {
            None => return Err("missing `version`".to_owned()),
            Some(toml::Value::Integer(VERSION)) => {}
            Some(other) => return Err(format!("unsupported version {other}")),
        }
        toml::from_str(text).map_err(one_line)
    }

    pub(super) fn path(&self, entry: Entry) -> Option<&Path> {
        match entry {
            Entry::Policy => self.policy.as_deref(),
            Entry::Image => self.image.as_deref(),
        }
    }
}
