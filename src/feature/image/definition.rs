//! The file that describes what to install in an image: `sour image build --file`.

mod source;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::Path;

use crate::feature::config::Config;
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
#[derive(Clone, Copy)]
pub struct Shared<'a> {
    /// Where repositories are cached.
    pub data_dir: Option<&'a Path>,
    pub refresh: Refresh,
    /// Use this commit, whatever the definition names.
    pub commit: Option<&'a str>,
    /// What a definition that names no repository of its own extends, if anything.
    pub base: Option<&'a Checkout>,
}

/// What a definition says itself, as opposed to what it gets from a repository it extends.
struct Local {
    source: Source,
    /// Its scripts, read.
    steps: Vec<Step>,
}

impl Local {
    fn from_file(path: &Path) -> Result<Self, ImageError> {
        let source = Source::parse(&read(path)?)?;
        let folder = path.parent().unwrap_or(Path::new(""));
        let steps = source.read_scripts(&|script| read(&folder.join(script)), "")?;
        Ok(Self { source, steps })
    }

    /// A definition written inside another file, whose folder its scripts are relative to.
    fn from_table(table: &toml::Table, folder: &Path) -> Result<Self, ImageError> {
        let source = Source::from_table(table)?;
        let steps = source.read_scripts(&|script| read(&folder.join(script)), "")?;
        Ok(Self { source, steps })
    }

    /// This over `file`: the same rules as for a definition over the one it extends, and the
    /// scripts of the file run first. Only one `extends` is kept, this one's if it has any.
    fn over(mut self, mut file: Self) -> Self {
        let extends = self.source.extends.take().or(file.source.extends.take());
        let mut source = self.source.on_top_of(file.source);
        source.extends = extends;
        file.steps.extend(self.steps);
        Self {
            source,
            steps: file.steps,
        }
    }
}

impl Definition {
    pub fn load(path: &Path, shared: &Shared) -> Result<Self, ImageError> {
        Self::finish(Local::from_file(path)?, shared)
    }

    /// The image a config describes. Its repository is checked out once, for everything that
    /// extends it. `None` if the config has no `image` section and the repository no definition.
    pub fn load_config(path: &Path, shared: &Shared) -> Result<Option<Self>, ImageError> {
        let config = Config::load(path)?;
        let base = config.checkout(shared.data_dir, shared.refresh, shared.commit)?;
        config.image(&Shared {
            base: base.as_ref(),
            ..*shared
        })
    }

    /// The definition that a section of a config holds: the file it names, if any, with what is
    /// written in the section itself on top. Scripts are relative to `folder`, the config's, and
    /// those of the file to the file's own folder.
    pub fn load_section(
        folder: &Path,
        file: Option<&Path>,
        inline: &toml::Table,
        shared: &Shared,
    ) -> Result<Self, ImageError> {
        let inline = Local::from_table(inline, folder)?;
        let local = match file {
            Some(file) => inline.over(Local::from_file(&folder.join(file))?),
            None => inline,
        };
        Self::finish(local, shared)
    }

    fn finish(local: Local, shared: &Shared) -> Result<Self, ImageError> {
        let Local { mut source, steps } = local;
        let checkout = match (source.extends.take(), shared.base) {
            (Some(reference), _) => checkout(&reference, shared)?,
            (None, Some(base)) => base.clone(),
            (None, None) => return assemble(source, steps, None),
        };
        let (base, mut base_steps) = load_base(&checkout)?;
        base_steps.extend(steps);
        assemble(source.on_top_of(base), base_steps, Some(checkout))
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
