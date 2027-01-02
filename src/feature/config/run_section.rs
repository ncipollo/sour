//! The `run` table of the config: what `sour run` does when the command line says nothing.

use serde::Deserialize;
use toml::Value;

use crate::feature::config::ConfigError;

/// Settings for `sour run`. Only the config itself sets them; `extends` does not bring any.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunSettings {
    /// The image runs clone when `--image` is not given.
    image: Option<String>,
}

impl RunSettings {
    pub(super) fn parse(value: Value) -> Result<Self, ConfigError> {
        let invalid = |reason: String| ConfigError::Invalid(format!("`run` {reason}"));
        let Value::Table(table) = value else {
            return Err(invalid("must be a table".to_owned()));
        };
        let settings: Self = Value::Table(table)
            .try_into()
            .map_err(|error: toml::de::Error| invalid(error.message().replace('\n', " ")))?;
        if settings
            .image
            .as_deref()
            .is_some_and(|name| name.trim().is_empty())
        {
            return Err(invalid("has an empty `image`".to_owned()));
        }
        Ok(settings)
    }

    pub fn image(&self) -> Option<&str> {
        self.image.as_deref()
    }
}
