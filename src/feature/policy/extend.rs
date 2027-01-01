//! A policy built on one from a repository: `extends = "owner/repo"`.
//!
//! Local rules replace the base's rules for the same host, and local injections and variables
//! replace those of the same name. The base was written by someone else, so it may inject secrets
//! only if the local policy says so.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::mem;
use std::path::Path;

use crate::feature::policy::compile::{check_rules, compile_host};
use crate::feature::policy::host::Host;
use crate::feature::policy::include::merge;
use crate::feature::policy::load::{load, read};
use crate::feature::policy::{
    DenyRule, Injection, MatchKind, Policy, PolicyError, Rule, VERSION, compile,
};
use crate::feature::repo::{Checkout, GitRunner, Refresh, Repos};

/// A policy with everything it includes and extends merged in.
#[derive(Debug)]
pub struct Loaded {
    pub policy: Policy,
    /// The repository it was built on.
    pub checkout: Option<Checkout>,
    /// Injections of the base that no rule allows any more.
    dropped: Vec<String>,
}

impl Loaded {
    /// What the user should be told.
    pub fn notices(&self) -> Vec<String> {
        let used = self.checkout.as_ref();
        let used = used.map(|checkout| format!("using {}", checkout.describe()));
        let dropped = self.dropped.iter().map(|host| {
            format!("not injecting into {host}: your rules replace the ones that allowed it")
        });
        used.into_iter().chain(dropped).collect()
    }
}

/// [`load`], followed by the policy it extends, if any. `data_dir` is where repositories are
/// cached.
pub fn load_extended(
    path: &Path,
    data_dir: Option<&Path>,
    refresh: Refresh,
) -> Result<Loaded, PolicyError> {
    extend(load(path)?, None, data_dir, refresh)
}

/// `local` on top of the policy it extends, if any. One that names no repository of its own
/// extends `shared`, a checkout that the caller has already made.
pub fn extend(
    mut local: Policy,
    shared: Option<&Checkout>,
    data_dir: Option<&Path>,
    refresh: Refresh,
) -> Result<Loaded, PolicyError> {
    let checkout = match (local.extends.take(), shared) {
        (Some(reference), _) => {
            let data_dir = data_dir.ok_or(PolicyError::NoHome)?;
            Repos::new(&GitRunner, data_dir).checkout(&reference, refresh)?
        }
        (None, Some(shared)) => shared.clone(),
        (None, None) => {
            return Ok(Loaded {
                policy: local,
                checkout: None,
                dropped: Vec::new(),
            });
        }
    };
    let base = load_base(&checkout)?;
    if !base.inject.is_empty() && !local.extends_secrets {
        return Err(PolicyError::SecretsNotAllowed(checkout.repo().to_owned()));
    }
    let (policy, dropped) = overlay(base, local);
    Ok(Loaded {
        policy,
        checkout: Some(checkout),
        dropped,
    })
}

/// The repository's policy, reading nothing from outside the repository.
fn load_base(checkout: &Checkout) -> Result<Policy, PolicyError> {
    let file = checkout.policy_file()?;
    let mut base = read(&file).map_err(|error| PolicyError::in_file(&file, error))?;
    if base.extends.is_some() || base.extends_secrets {
        return Err(PolicyError::in_file(&file, PolicyError::NestedExtends));
    }
    check_rules(&base).map_err(|error| PolicyError::in_file(&file, error))?;
    for injection in &mut base.inject {
        injection.file = Some(file.clone());
    }
    if base.include.is_empty() {
        return Ok(base);
    }
    merge(base, &file, &|included| Ok(checkout.confine(included)?))
}

/// Puts `local` on top of `base`. Also returns the hosts whose injection had to go.
pub(super) fn overlay(mut base: Policy, mut local: Policy) -> (Policy, Vec<String>) {
    let replaced = override_rules(
        (&mut base.allow, &mut base.deny),
        (mem::take(&mut local.allow), mem::take(&mut local.deny)),
    );
    base.inject
        .retain(|theirs| !local.inject.iter().any(|ours| same_header(ours, theirs)));
    let dropped = drop_uncovered(&mut base, &replaced);
    base.inject.append(&mut local.inject);
    base.env.append(&mut local.env);
    base.include = mem::take(&mut local.include);
    base.extends = None;
    base.extends_secrets = false;
    (base, dropped)
}

/// Hosts that local rules took over from a base.
pub(crate) type Replaced = BTreeSet<(MatchKind, String)>;

/// Adds the local rules to the base's, after dropping every base rule for a host that a local rule
/// names.
pub(crate) fn override_rules(
    (allow, deny): (&mut Vec<Rule>, &mut Vec<DenyRule>),
    (mut local_allow, mut local_deny): (Vec<Rule>, Vec<DenyRule>),
) -> Replaced {
    let ours = local_allow.iter().map(|rule| &rule.host);
    let ours = ours.chain(local_deny.iter().map(|rule| &rule.host));
    let replaced: Replaced = ours.filter_map(|host| host_of(host)).collect();
    let kept = |pattern: &str| host_of(pattern).is_none_or(|host| !replaced.contains(&host));
    allow.retain(|rule| kept(&rule.host));
    deny.retain(|rule| kept(&rule.host));
    allow.append(&mut local_allow);
    deny.append(&mut local_deny);
    replaced
}

/// A host pattern in its normalized form. `None` for a bad one, which `compile` will report.
fn host_of(pattern: &str) -> Option<(MatchKind, String)> {
    compile_host(pattern).ok()
}

fn same_header(ours: &Injection, theirs: &Injection) -> bool {
    host_of(&ours.host) == host_of(&theirs.host) && ours.header.eq_ignore_ascii_case(&theirs.header)
}

/// Removes the base's injections into hosts that lost their `allow` rule to a local one. Without
/// this, denying such a host would make the policy invalid.
fn drop_uncovered(merged: &mut Policy, replaced: &Replaced) -> Vec<String> {
    let allow = Policy {
        allow: mem::take(&mut merged.allow),
        ..empty()
    };
    let compiled = compile(&allow)
        .map(|policy| policy.allow)
        .unwrap_or_default();
    merged.allow = allow.allow;
    let mut dropped = Vec::new();
    merged.inject.retain(|injection| {
        let Some((kind, name)) = host_of(&injection.host) else {
            return true;
        };
        let covered =
            Host::parse(&name).is_some_and(|host| compiled.iter().any(|rule| rule.names(&host)));
        if covered || !replaced.contains(&(kind, name.clone())) {
            return true;
        }
        dropped.push(name);
        false
    });
    dropped
}

fn empty() -> Policy {
    Policy {
        version: VERSION,
        extends: None,
        extends_secrets: false,
        include: Vec::new(),
        allow: Vec::new(),
        deny: Vec::new(),
        inject: Vec::new(),
        env: Default::default(),
    }
}
