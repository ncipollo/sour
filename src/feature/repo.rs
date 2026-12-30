//! Shared configuration kept in a git repository.
//!
//! Each repository has a mirror under `<data dir>/repos/`, and every commit that gets used is
//! checked out into a folder of its own that is never changed again. A run that refreshes the
//! mirror therefore cannot change files another run is reading.
//!
//! What is in a repository was written by someone else: see [`Checkout::confine`].

mod checkout;
mod error;
mod git;
mod manifest;
mod reference;
#[cfg(test)]
mod tests;

use std::fs::{self, DirBuilder, File};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use crate::feature::command::CommandRunner;
use git::Git;

pub use checkout::Checkout;
pub use error::RepoError;
pub use git::GitRunner;
pub use reference::Reference;

/// Whether to ask the remote for changes before using a repository.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Refresh {
    /// Fetch, and fail if that fails: an old copy may be more permissive than the current one.
    #[default]
    Fetch,
    /// Use the cached copy without touching the network.
    Offline,
}

impl Refresh {
    /// From an `--offline` flag.
    pub fn offline(offline: bool) -> Self {
        if offline { Self::Offline } else { Self::Fetch }
    }
}

/// The cached repositories.
pub struct Repos<'a> {
    runner: &'a dyn CommandRunner,
    dir: PathBuf,
}

impl<'a> Repos<'a> {
    pub fn new(runner: &'a dyn CommandRunner, data_dir: &Path) -> Self {
        Self {
            runner,
            dir: data_dir.join("repos"),
        }
    }

    /// The files of the commit `reference` names.
    pub fn checkout(&self, reference: &Reference, refresh: Refresh) -> Result<Checkout, RepoError> {
        let entry = self.dir.join(reference.key());
        create_dir(&entry)?;
        // Held until the checkout exists. Others wait for it.
        let _lock = lock(&entry)?;
        let git = Git::new(self.runner, reference, entry.join("git"));
        match refresh {
            Refresh::Fetch => git.refresh()?,
            Refresh::Offline if !git.is_cloned() => {
                return Err(RepoError::NotCached(reference.to_string()));
            }
            Refresh::Offline => {}
        }
        let commit = git.resolve()?;
        let root = materialize(&git, &entry.join("commits"), &commit)?;
        Checkout::new(reference, commit, &root)
    }
}

fn create_dir(dir: &Path) -> Result<(), RepoError> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(RepoError::Cache)
}

fn lock(entry: &Path) -> Result<File, RepoError> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(entry.join("lock"))
        .map_err(RepoError::Cache)?;
    file.lock().map_err(RepoError::Cache)?;
    Ok(file)
}

/// Checks `commit` out, unless it already is. It takes its name only once it is complete.
fn materialize(git: &Git, commits: &Path, commit: &str) -> Result<PathBuf, RepoError> {
    let root = commits.join(commit);
    if root.is_dir() {
        return Ok(root);
    }
    let partial = commits.join(format!("{commit}.partial"));
    if partial.exists() {
        fs::remove_dir_all(&partial).map_err(RepoError::Cache)?;
    }
    create_dir(&partial)?;
    git.checkout(commit, &partial)?;
    fs::rename(&partial, &root).map_err(RepoError::Cache)?;
    Ok(root)
}
