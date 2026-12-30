//! The `git` and `gh` commands behind a cache entry.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::feature::command::{self, CommandError, CommandOutput, CommandRunner};
use crate::feature::repo::reference::{SCHEMES, redact};
use crate::feature::repo::{Reference, RepoError};
use crate::feature::watchdog::Scope;

/// Gives up on an HTTP transfer that stalls.
const STALL: [&str; 4] = [
    "-c",
    "http.lowSpeedLimit=1000",
    "-c",
    "http.lowSpeedTime=60",
];

/// Runs `git` and `gh` so that neither ever stops to ask for anything.
#[derive(Debug, Default)]
pub struct GitRunner;

impl CommandRunner for GitRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, CommandError> {
        let mut command = Command::new(program);
        command
            .args(args)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GH_PROMPT_DISABLED", "1")
            .env("GIT_ALLOW_PROTOCOL", SCHEMES.join(":"));
        if env::var_os("GIT_SSH_COMMAND").is_none() {
            command.env(
                "GIT_SSH_COMMAND",
                "ssh -o BatchMode=yes -o ConnectTimeout=30",
            );
        }
        command::capture(&mut command, program, Scope::Tree)
    }
}

/// One repository's mirror.
pub(super) struct Git<'a> {
    runner: &'a dyn CommandRunner,
    reference: &'a Reference,
    mirror: PathBuf,
}

impl<'a> Git<'a> {
    pub(super) fn new(
        runner: &'a dyn CommandRunner,
        reference: &'a Reference,
        mirror: PathBuf,
    ) -> Self {
        Self {
            runner,
            reference,
            mirror,
        }
    }

    pub(super) fn is_cloned(&self) -> bool {
        self.mirror.join("HEAD").is_file()
    }

    /// Clones the mirror, or brings it up to date.
    pub(super) fn refresh(&self) -> Result<(), RepoError> {
        if !self.is_cloned() {
            return self.clone_mirror();
        }
        self.remote(&["fetch", "--prune", "--quiet", "origin"])?;
        self.follow_default_branch()
    }

    /// The commit the reference names.
    pub(super) fn resolve(&self) -> Result<String, RepoError> {
        let revision = self.reference.revision().unwrap_or("HEAD");
        let candidates = [
            format!("refs/tags/{revision}"),
            format!("refs/heads/{revision}"),
            revision.to_owned(),
        ];
        for candidate in candidates {
            let commit = format!("{candidate}^{{commit}}");
            let output = self.local(&["rev-parse", "--verify", "--quiet", &commit])?;
            if output.success {
                return Ok(output.stdout.trim().to_owned());
            }
        }
        Err(RepoError::UnknownRevision {
            repo: self.reference.to_string(),
            revision: revision.to_owned(),
        })
    }

    /// Writes the files of `commit` into the empty folder `into`.
    pub(super) fn checkout(&self, commit: &str, into: &Path) -> Result<(), RepoError> {
        // Left by an earlier checkout, it would bring that commit's files along.
        match std::fs::remove_file(self.mirror.join("index")) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(RepoError::Cache(error));
            }
            _ => {}
        }
        let tree = format!("--work-tree={}", text(into)?);
        let output = self.local(&[&tree, "checkout", "--force", commit, "--", "."])?;
        self.succeeded(output).map(drop)
    }

    fn clone_mirror(&self) -> Result<(), RepoError> {
        let partial = self.mirror.with_extension("partial");
        clear(&partial)?;
        let into = text(&partial)?;
        if !self.clone_with_gh(into)? {
            clear(&partial)?;
            let url = self.reference.url();
            let output = self.invoke(
                "git",
                &[
                    &STALL[..],
                    &["clone", "--mirror", "--quiet", "--", &url, into],
                ]
                .concat(),
            )?;
            self.succeeded(output)?;
        }
        std::fs::rename(&partial, &self.mirror).map_err(RepoError::Cache)
    }

    /// `gh` knows the user's login, which plain `git` may not. `false` when `git` should try.
    fn clone_with_gh(&self, into: &str) -> Result<bool, RepoError> {
        let Some(name) = self.reference.github() else {
            return Ok(false);
        };
        if !self.has_gh() {
            return Ok(false);
        }
        let args = ["repo", "clone", name, into, "--", "--mirror", "--quiet"];
        Ok(self.invoke("gh", &args)?.success)
    }

    fn has_gh(&self) -> bool {
        self.runner
            .run("gh", &["--version"])
            .is_ok_and(|output| output.success)
    }

    /// A command that talks to the remote.
    fn remote(&self, args: &[&str]) -> Result<CommandOutput, RepoError> {
        let mut all = STALL.to_vec();
        // Asked after the user's own helpers.
        if self.reference.github().is_some() && self.has_gh() {
            all.extend(["-c", "credential.helper=!gh auth git-credential"]);
        }
        let dir = format!("--git-dir={}", text(&self.mirror)?);
        all.push(&dir);
        all.extend(args);
        let output = self.invoke("git", &all)?;
        self.succeeded(output)
    }

    fn local(&self, args: &[&str]) -> Result<CommandOutput, RepoError> {
        let dir = format!("--git-dir={}", text(&self.mirror)?);
        self.invoke("git", &[&[dir.as_str()], args].concat())
    }

    /// A fetch leaves `HEAD` alone, so a renamed default branch has to be followed.
    fn follow_default_branch(&self) -> Result<(), RepoError> {
        let output = self.remote(&["ls-remote", "--symref", "origin", "HEAD"])?;
        let branch = output.stdout.lines().find_map(|line| {
            let target = line.strip_prefix("ref: ")?.split_whitespace().next()?;
            target.starts_with("refs/heads/").then_some(target)
        });
        let Some(branch) = branch else {
            return Ok(());
        };
        let output = self.local(&["symbolic-ref", "HEAD", branch])?;
        self.succeeded(output).map(drop)
    }

    fn invoke(&self, program: &str, args: &[&str]) -> Result<CommandOutput, RepoError> {
        self.runner.run(program, args).map_err(RepoError::Command)
    }

    fn succeeded(&self, output: CommandOutput) -> Result<CommandOutput, RepoError> {
        if output.success {
            return Ok(output);
        }
        let url = self.reference.url();
        let stderr = output.stderr.replace(&url, &redact(&url));
        let reason = stderr
            .lines()
            .find(|line| line.starts_with("fatal:") || line.starts_with("error:"))
            .or_else(|| stderr.trim().lines().last())
            .unwrap_or("no error output");
        Err(RepoError::Git {
            repo: self.reference.to_string(),
            reason: reason.to_owned(),
        })
    }
}

fn clear(dir: &Path) -> Result<(), RepoError> {
    match std::fs::remove_dir_all(dir) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(RepoError::Cache(error)),
        _ => Ok(()),
    }
}

fn text(path: &Path) -> Result<&str, RepoError> {
    path.to_str()
        .ok_or_else(|| RepoError::Cache(std::io::Error::other("the path is not valid UTF-8")))
}
