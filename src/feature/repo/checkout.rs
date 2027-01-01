//! The files of one commit.

use std::fs;
use std::path::{Path, PathBuf};

use crate::feature::repo::manifest::{Entry, Manifest};
use crate::feature::repo::{Reference, RepoError};

#[derive(Debug, Clone)]
pub struct Checkout {
    repo: String,
    commit: String,
    /// Canonical, so that what is inside it can be told from what is not.
    root: PathBuf,
}

impl Checkout {
    pub(super) fn new(
        reference: &Reference,
        commit: String,
        root: &Path,
    ) -> Result<Self, RepoError> {
        Ok(Self {
            repo: reference.to_string(),
            commit,
            root: fs::canonicalize(root).map_err(RepoError::Cache)?,
        })
    }

    pub fn commit(&self) -> &str {
        &self.commit
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// What is in use, for the user and the logs.
    pub fn describe(&self) -> String {
        let short = self.commit.get(..12).unwrap_or(&self.commit);
        format!("{} at {short}", self.repo)
    }

    /// The repository and the whole commit id.
    pub fn full_name(&self) -> String {
        format!("{} {}", self.repo, self.commit)
    }

    /// The repository, as it was named.
    pub fn repo(&self) -> &str {
        &self.repo
    }

    /// The policy file that `sour.toml` names.
    pub fn policy_file(&self) -> Result<PathBuf, RepoError> {
        self.entry(Entry::Policy)
    }

    /// The image definition that `sour.toml` names.
    pub fn image_file(&self) -> Result<PathBuf, RepoError> {
        self.entry(Entry::Image)
    }

    /// Whether `sour.toml` names a policy file.
    pub fn has_policy(&self) -> Result<bool, RepoError> {
        self.offers(Entry::Policy)
    }

    /// Whether `sour.toml` names an image definition.
    pub fn has_image(&self) -> Result<bool, RepoError> {
        self.offers(Entry::Image)
    }

    fn offers(&self, entry: Entry) -> Result<bool, RepoError> {
        Ok(self.manifest()?.path(entry).is_some())
    }

    /// The real location of a file the repository refers to. Everything read from a checkout goes
    /// through here: a path or a symlink that leads elsewhere would hand the repository files
    /// from the Mac.
    pub fn confine(&self, path: &Path) -> Result<PathBuf, RepoError> {
        let path = self.root.join(path);
        let real = fs::canonicalize(&path).map_err(|error| RepoError::File {
            repo: self.repo.clone(),
            path: self.relative(&path),
            error,
        })?;
        if real.starts_with(&self.root) {
            return Ok(real);
        }
        Err(RepoError::Outside {
            repo: self.repo.clone(),
            path: self.relative(&path),
        })
    }

    fn relative(&self, path: &Path) -> PathBuf {
        path.strip_prefix(&self.root).unwrap_or(path).to_owned()
    }

    fn manifest(&self) -> Result<Manifest, RepoError> {
        let file = self.confine(Path::new(Manifest::FILE))?;
        Manifest::load(&file).map_err(|reason| RepoError::Manifest {
            repo: self.repo.clone(),
            reason,
        })
    }

    fn entry(&self, entry: Entry) -> Result<PathBuf, RepoError> {
        let manifest = self.manifest()?;
        let path = manifest.path(entry).ok_or_else(|| RepoError::NoEntry {
            repo: self.repo.clone(),
            key: entry.key(),
        })?;
        self.confine(path)
    }
}
