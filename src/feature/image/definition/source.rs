//! A definition as written, and how one is laid over another.

use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::feature::image::definition::{Step, VERSION};
use crate::feature::image::{Flavor, ImageError, Os};
use crate::feature::policy::{DenyRule, Rule, override_rules};
use crate::feature::repo::Reference;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Source {
    version: i64,
    /// A repository whose definition this one builds on.
    pub(super) extends: Option<Reference>,
    /// Required, here or in the base.
    pub(super) name: Option<String>,
    pub(super) flavor: Option<Flavor>,
    pub(super) os: Option<Os>,
    #[serde(default)]
    pub(super) packages: Vec<String>,
    /// Relative to the definition file's folder.
    #[serde(default)]
    scripts: Vec<PathBuf>,
    #[serde(default)]
    pub(super) allow: Vec<Rule>,
    #[serde(default)]
    pub(super) deny: Vec<DenyRule>,
}

impl Source {
    pub(super) fn parse(text: &str) -> Result<Self, ImageError> {
        let source: Self = toml::from_str(text).map_err(|error| {
            let start = error.span().map_or(0, |span| span.start);
            let line = text.bytes().take(start).filter(|&b| b == b'\n').count() + 1;
            let message = error.message().replace('\n', " ");
            ImageError::Definition(format!("line {line}: {message}"))
        })?;
        if source.version != VERSION {
            let found = source.version;
            return Err(ImageError::Definition(format!(
                "unsupported version {found}; this build reads {VERSION}"
            )));
        }
        Ok(source)
    }

    /// The definition that `table` holds: the keys of a definition file, without `version`.
    pub(super) fn from_table(table: &toml::Table) -> Result<Self, ImageError> {
        let mut table = table.clone();
        table.insert("version".to_owned(), toml::Value::Integer(VERSION));
        toml::Value::Table(table)
            .try_into()
            .map_err(|error: toml::de::Error| {
                ImageError::Definition(error.message().replace('\n', " "))
            })
    }

    /// A step for each script, with `origin` added to its label.
    pub(super) fn read_scripts(
        &self,
        script: &dyn Fn(&Path) -> Result<String, ImageError>,
        origin: &str,
    ) -> Result<Vec<Step>, ImageError> {
        let step = |path: &PathBuf| {
            Ok(Step {
                label: format!("running {}{origin}", path.display()),
                script: script(path)?,
            })
        };
        self.scripts.iter().map(step).collect()
    }

    /// This definition over `base`: its own values win, packages are added together and its rules
    /// replace the base's for the same host.
    pub(super) fn on_top_of(self, mut base: Self) -> Self {
        for package in self.packages {
            if !base.packages.contains(&package) {
                base.packages.push(package);
            }
        }
        override_rules((&mut base.allow, &mut base.deny), (self.allow, self.deny));
        Self {
            name: self.name.or(base.name),
            flavor: self.flavor.or(base.flavor),
            os: self.os.or(base.os),
            ..base
        }
    }
}
