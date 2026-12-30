//! The file that describes what to install in an image: `sour image build --file`.

#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::feature::image::{Flavor, ImageError, Os};
use crate::feature::policy::{self, CompiledPolicy, DenyRule, Policy, Rule};

const VERSION: i64 = 1;
/// What a Homebrew formula, cask or tap path is made of, besides letters and digits.
const PACKAGE_PUNCTUATION: &[u8] = b"@+._-/";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    version: i64,
    name: String,
    #[serde(default)]
    flavor: Flavor,
    #[serde(default)]
    os: Os,
    #[serde(default)]
    packages: Vec<String>,
    /// Relative to the definition file's folder.
    #[serde(default)]
    scripts: Vec<PathBuf>,
    #[serde(default)]
    allow: Vec<Rule>,
    #[serde(default)]
    deny: Vec<DenyRule>,
}

/// A definition that has been checked, with its scripts read.
#[derive(Debug)]
pub struct Definition {
    pub name: String,
    pub flavor: Flavor,
    pub os: Os,
    /// What may be reached while installing.
    pub policy: CompiledPolicy,
    /// Run in order: the packages, then each script.
    pub steps: Vec<Step>,
}

#[derive(Debug)]
pub struct Step {
    /// What to call it when telling the user.
    pub label: String,
    pub script: String,
}

impl Definition {
    pub fn load(path: &Path) -> Result<Self, ImageError> {
        let text = read(path)?;
        let folder = path.parent().unwrap_or(Path::new(""));
        parse(&text, &|script| read(&folder.join(script)))
    }
}

fn read(path: &Path) -> Result<String, ImageError> {
    fs::read_to_string(path).map_err(|source| ImageError::Read {
        path: path.to_owned(),
        source,
    })
}

/// Parses the text of a definition, getting each script's contents from `script`.
pub(crate) fn parse(
    text: &str,
    script: &dyn Fn(&Path) -> Result<String, ImageError>,
) -> Result<Definition, ImageError> {
    let source: Source = toml::from_str(text).map_err(|error| {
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
    let mut steps = Vec::new();
    if !source.packages.is_empty() {
        steps.push(packages_step(&source.packages)?);
    }
    for path in &source.scripts {
        steps.push(Step {
            label: format!("running {}", path.display()),
            script: script(path)?,
        });
    }
    let policy = policy::compile(&Policy {
        version: VERSION,
        extends: None,
        extends_secrets: false,
        include: Vec::new(),
        allow: source.allow,
        deny: source.deny,
        inject: Vec::new(),
        env: Default::default(),
    })?;
    Ok(Definition {
        name: source.name,
        flavor: source.flavor,
        os: source.os,
        policy,
        steps,
    })
}

/// One `brew install` of everything. The names are checked, so that quoting them is enough.
fn packages_step(packages: &[String]) -> Result<Step, ImageError> {
    let usable = |name: &str| {
        !name.is_empty()
            && !name.starts_with('-')
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || PACKAGE_PUNCTUATION.contains(&b))
    };
    if let Some(name) = packages.iter().find(|name| !usable(name)) {
        return Err(ImageError::Definition(format!(
            "unusable package name {name:?}"
        )));
    }
    let names: Vec<String> = packages.iter().map(|name| format!("'{name}'")).collect();
    Ok(Step {
        label: format!("installing {}", packages.join(", ")),
        script: format!(
            "#!/bin/bash\nexport HOMEBREW_NO_AUTO_UPDATE=1 NONINTERACTIVE=1\nbrew install {}\n",
            names.join(" ")
        ),
    })
}
