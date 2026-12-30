//! How a configuration file names a repository: `owner/repo` on GitHub or a clone URL, either one
//! with an optional `#ref`.

use std::fmt;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::feature::repo::RepoError;

/// The transports a URL may use. Git has others that run commands.
pub(super) const SCHEMES: [&str; 3] = ["https", "ssh", "file"];

#[derive(Debug, Clone, PartialEq, Eq)]
enum Location {
    /// `owner/repo` on GitHub.
    GitHub(String),
    Url(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Reference {
    location: Location,
    /// A tag, branch or commit; the default branch when absent.
    revision: Option<String>,
}

impl Reference {
    pub fn parse(text: &str) -> Result<Self, RepoError> {
        let (location, revision) = match text.rsplit_once('#') {
            Some((location, revision)) => (location, Some(revision)),
            None => (text, None),
        };
        let invalid = || RepoError::Reference(redact(text));
        if revision.is_some_and(|revision| !is_revision(revision)) {
            return Err(invalid());
        }
        let location = if is_url(location) {
            Location::Url(location.to_owned())
        } else if is_shorthand(location) {
            Location::GitHub(location.to_owned())
        } else {
            return Err(invalid());
        };
        Ok(Self {
            location,
            revision: revision.map(str::to_owned),
        })
    }

    /// The same repository at `commit`, to read again exactly what was read before.
    pub fn pinned(&self, commit: &str) -> Self {
        Self {
            location: self.location.clone(),
            revision: Some(commit.to_owned()),
        }
    }

    /// What to hand `git clone`.
    pub(super) fn url(&self) -> String {
        match &self.location {
            Location::GitHub(name) => format!("https://github.com/{name}.git"),
            Location::Url(url) => url.clone(),
        }
    }

    /// `owner/repo`, when that is how it was named.
    pub(super) fn github(&self) -> Option<&str> {
        match &self.location {
            Location::GitHub(name) => Some(name),
            Location::Url(_) => None,
        }
    }

    pub(super) fn revision(&self) -> Option<&str> {
        self.revision.as_deref()
    }

    /// The folder its cache is in: readable, and different for every URL.
    pub(super) fn key(&self) -> String {
        let url = self.url();
        let name = url.trim_end_matches('/').trim_end_matches(".git");
        let name = name.rsplit(['/', ':']).next().unwrap_or_default();
        let name: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(40)
            .collect();
        let digest = Sha256::digest(url.as_bytes());
        let hash: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
        format!("{name}-{hash}")
    }
}

impl TryFrom<String> for Reference {
    type Error = RepoError;

    fn try_from(text: String) -> Result<Self, RepoError> {
        Self::parse(&text)
    }
}

/// Never shows a password or token written into a URL.
impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.location {
            Location::GitHub(name) => write!(f, "{name}")?,
            Location::Url(url) => write!(f, "{}", redact(url))?,
        }
        match &self.revision {
            Some(revision) => write!(f, "#{revision}"),
            None => Ok(()),
        }
    }
}

/// `text` without the `user:password@` of a `scheme://` URL.
pub(super) fn redact(text: &str) -> String {
    let Some((scheme, rest)) = text.split_once("://") else {
        return text.to_owned();
    };
    let end = rest.find('/').unwrap_or(rest.len());
    match rest[..end].rfind('@') {
        Some(at) => format!("{scheme}://{}", &rest[at + 1..]),
        None => text.to_owned(),
    }
}

fn is_plain(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with('-')
        && !text.chars().any(|c| c.is_whitespace() || c.is_control())
}

fn is_revision(revision: &str) -> bool {
    is_plain(revision) && !revision.contains(['^', '~', ':', '?', '*', '[', '\\'])
}

/// A `scheme://` URL, or the `user@host:path` that `ssh` uses.
fn is_url(text: &str) -> bool {
    if !is_plain(text) {
        return false;
    }
    if let Some((scheme, rest)) = text.split_once("://") {
        return SCHEMES.contains(&scheme) && !rest.is_empty();
    }
    text.split_once(':').is_some_and(|(host, path)| {
        host.contains('@') && !host.contains('/') && !path.is_empty() && !path.starts_with(':')
    })
}

fn is_shorthand(text: &str) -> bool {
    let part = |part: &str| {
        !part.is_empty()
            && !part.starts_with('-')
            && part != "."
            && part != ".."
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
    };
    text.split_once('/')
        .is_some_and(|(owner, repo)| part(owner) && part(repo))
}
