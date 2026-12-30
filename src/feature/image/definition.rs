//! The file that describes what to install in an image: `sour image build --file`.

mod source;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::Path;

use crate::feature::image::{Flavor, ImageError, Os};
use crate::feature::policy::{self, CompiledPolicy, Policy};
use crate::feature::repo::{Checkout, GitRunner, Reference, Refresh, Repos};
use source::Source;

const VERSION: i64 = 1;
/// What a Homebrew formula, cask or tap path is made of, besides letters and digits.
const PACKAGE_PUNCTUATION: &[u8] = b"@+._-/";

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
    /// The repository it was built on.
    pub checkout: Option<Checkout>,
}

#[derive(Debug)]
pub struct Step {
    /// What to call it when telling the user.
    pub label: String,
    pub script: String,
}

/// How to get at the repository a definition extends.
pub struct Shared<'a> {
    /// Where repositories are cached.
    pub data_dir: Option<&'a Path>,
    pub refresh: Refresh,
    /// Use this commit, whatever the definition names.
    pub commit: Option<&'a str>,
}

impl Definition {
    pub fn load(path: &Path, shared: &Shared) -> Result<Self, ImageError> {
        let mut local = Source::parse(&read(path)?)?;
        let folder = path.parent().unwrap_or(Path::new(""));
        let steps = local.read_scripts(&|script| read(&folder.join(script)), "")?;
        let Some(reference) = local.extends.take() else {
            return assemble(local, steps, None);
        };
        let checkout = checkout(&reference, shared)?;
        let (base, mut base_steps) = load_base(&checkout)?;
        base_steps.extend(steps);
        assemble(local.on_top_of(base), base_steps, Some(checkout))
    }
}

fn checkout(reference: &Reference, shared: &Shared) -> Result<Checkout, ImageError> {
    let data_dir = shared.data_dir.ok_or(ImageError::NoHome)?;
    let pinned = shared.commit.map(|commit| reference.pinned(commit));
    let reference = pinned.as_ref().unwrap_or(reference);
    Ok(Repos::new(&GitRunner, data_dir).checkout(reference, shared.refresh)?)
}

/// The repository's definition and its scripts, reading nothing from outside the repository.
fn load_base(checkout: &Checkout) -> Result<(Source, Vec<Step>), ImageError> {
    let file = checkout.image_file()?;
    let base = Source::parse(&read(&file)?)?;
    if base.extends.is_some() {
        return Err(ImageError::Definition(format!(
            "the definition in {} cannot use `extends` itself",
            checkout.repo()
        )));
    }
    let folder = file.parent().unwrap_or(Path::new(""));
    let origin = format!(" from {}", checkout.repo());
    let steps = base.read_scripts(
        &|script| read(&checkout.confine(&folder.join(script))?),
        &origin,
    )?;
    Ok((base, steps))
}

fn read(path: &Path) -> Result<String, ImageError> {
    fs::read_to_string(path).map_err(|source| ImageError::Read {
        path: path.to_owned(),
        source,
    })
}

/// Checks the merged definition. `scripts` are its steps after the packages.
fn assemble(
    source: Source,
    scripts: Vec<Step>,
    checkout: Option<Checkout>,
) -> Result<Definition, ImageError> {
    let name = source
        .name
        .ok_or_else(|| ImageError::Definition("missing field `name`".to_owned()))?;
    let mut steps = Vec::new();
    if !source.packages.is_empty() {
        steps.push(packages_step(&source.packages)?);
    }
    steps.extend(scripts);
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
        name,
        flavor: source.flavor.unwrap_or_default(),
        os: source.os.unwrap_or_default(),
        policy,
        steps,
        checkout,
    })
}

/// Parses the text of a definition on its own, getting each script's contents from `script`.
#[cfg(test)]
pub(crate) fn parse(
    text: &str,
    script: &dyn Fn(&Path) -> Result<String, ImageError>,
) -> Result<Definition, ImageError> {
    let source = Source::parse(text)?;
    let steps = source.read_scripts(script, "")?;
    assemble(source, steps, None)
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
