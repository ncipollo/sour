//! One section of the config: what to use for the policy, or for the image.

use std::path::PathBuf;

use toml::{Table, Value};

use crate::feature::config::ConfigError;

const FILE: &str = "file";

/// A section names a file, holds the settings itself, or both. A bare string is a file alone.
#[derive(Debug, Default)]
pub struct Section {
    /// Relative to the config's folder.
    file: Option<PathBuf>,
    /// The keys of the file format, without `version`.
    inline: Table,
}

impl Section {
    pub(super) fn parse(name: &str, value: Value) -> Result<Self, ConfigError> {
        let invalid = |reason: &str| ConfigError::Invalid(format!("`{name}` {reason}"));
        match value {
            Value::String(file) => Ok(Self::from_file(file)),
            Value::Table(mut inline) => {
                let file = match inline.remove(FILE) {
                    None => None,
                    Some(Value::String(file)) => Some(file),
                    Some(_) => return Err(invalid("has a `file` that is not a path")),
                };
                if inline.contains_key("version") {
                    return Err(invalid("cannot have its own `version`"));
                }
                Ok(Self {
                    file: file.map(PathBuf::from),
                    inline,
                })
            }
            _ => Err(invalid("must be a path or a table")),
        }
    }

    fn from_file(file: String) -> Self {
        Self {
            file: Some(PathBuf::from(file)),
            inline: Table::new(),
        }
    }

    pub fn file(&self) -> Option<&PathBuf> {
        self.file.as_ref()
    }

    pub fn inline(&self) -> &Table {
        &self.inline
    }
}
