use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::feature::policy::RuleError;
use crate::feature::policy::env::check_env;
use crate::feature::policy::host::Host;
use crate::feature::policy::inject::compile_injections;
use crate::feature::policy::method::compile_methods;
use crate::feature::policy::path::compile_paths;
use crate::feature::policy::{CompiledInjection, DenyRule, Policy, PolicyError, Rule, VERSION};

/// A validated, normalized policy. Serialized as JSON, it is the contract with proxy backends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledPolicy {
    pub version: i64,
    pub allow: Vec<CompiledRule>,
    pub deny: Vec<CompiledRule>,
    /// The values are not part of this: see [`crate::feature::secrets`].
    pub inject: Vec<CompiledInjection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledRule {
    #[serde(rename = "match")]
    pub kind: MatchKind,
    /// The normalized name or address. For [`MatchKind::Subdomain`], the part after `*.`, and for
    /// [`MatchKind::Any`], `*`.
    pub host: String,
    /// `None` is every port, which only a `deny` rule may have.
    pub ports: Option<Vec<u16>>,
    /// Uppercase. `None` is every method.
    pub methods: Option<Vec<String>>,
    /// Exact paths and prefixes ending in `/*`. `None` is every path.
    pub paths: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchKind {
    /// Every name, but no address. Only an `allow` rule can have it.
    Any,
    Exact,
    Subdomain,
    Ip,
}

impl CompiledPolicy {
    /// Whether a `*` rule allows hosts that the policy does not name.
    pub fn allows_every_host(&self) -> bool {
        self.allow.iter().any(|rule| rule.kind == MatchKind::Any)
    }
}

/// Validates every rule and normalizes it.
pub fn compile(policy: &Policy) -> Result<CompiledPolicy, PolicyError> {
    if policy.version != VERSION {
        return Err(PolicyError::UnsupportedVersion(policy.version.to_string()));
    }
    if !policy.include.is_empty() {
        return Err(PolicyError::UnresolvedInclude);
    }
    if policy.extends.is_some() {
        return Err(PolicyError::UnresolvedExtends);
    }
    check_env(&policy.env)?;
    let allow: Vec<CompiledRule> = policy
        .allow
        .iter()
        .map(compile_rule)
        .collect::<Result<_, _>>()?;
    Ok(CompiledPolicy {
        version: VERSION,
        inject: compile_injections(&policy.inject, &allow)?,
        deny: policy
            .deny
            .iter()
            .map(compile_deny)
            .collect::<Result<_, _>>()?,
        allow,
    })
}

/// Checks what one file of a split policy can be checked for on its own.
pub(super) fn check_rules(policy: &Policy) -> Result<(), PolicyError> {
    check_env(&policy.env)?;
    policy
        .allow
        .iter()
        .try_for_each(|r| compile_rule(r).map(drop))?;
    policy
        .deny
        .iter()
        .try_for_each(|r| compile_deny(r).map(drop))
}

fn compile_rule(rule: &Rule) -> Result<CompiledRule, PolicyError> {
    let (kind, host) = compile_host(&rule.host)?;
    Ok(CompiledRule {
        kind,
        host,
        ports: Some(compile_ports(&rule.host, &rule.ports)?),
        methods: compile_methods(&rule.host, rule.methods.as_deref())?,
        paths: compile_paths(&rule.host, rule.paths.as_deref())?,
    })
}

fn compile_deny(rule: &DenyRule) -> Result<CompiledRule, PolicyError> {
    let (kind, host) = compile_host(&rule.host)?;
    if kind == MatchKind::Any {
        return Err(RuleError::DenyAll.into());
    }
    let ports = rule.ports.as_deref();
    Ok(CompiledRule {
        kind,
        host,
        ports: ports.map(|p| compile_ports(&rule.host, p)).transpose()?,
        methods: compile_methods(&rule.host, rule.methods.as_deref())?,
        paths: compile_paths(&rule.host, rule.paths.as_deref())?,
    })
}

pub(super) fn compile_host(pattern: &str) -> Result<(MatchKind, String), PolicyError> {
    if pattern.is_empty() {
        return Err(RuleError::EmptyHost.into());
    }
    if pattern == "*" {
        return Ok((MatchKind::Any, pattern.to_owned()));
    }
    if let Some(suffix) = pattern.strip_prefix("*.") {
        return match Host::parse_unicode(suffix) {
            Some(Host::Name(name)) if name.contains('.') => Ok((MatchKind::Subdomain, name)),
            _ => Err(RuleError::InvalidWildcard(pattern.to_owned()).into()),
        };
    }
    if pattern.contains('*') {
        return Err(RuleError::InvalidWildcard(pattern.to_owned()).into());
    }
    match Host::parse_unicode(pattern) {
        Some(Host::Name(name)) => Ok((MatchKind::Exact, name)),
        Some(Host::Ip(address)) => Ok((MatchKind::Ip, address.to_string())),
        None => Err(RuleError::InvalidHost(pattern.to_owned()).into()),
    }
}

fn compile_ports(host: &str, ports: &[i64]) -> Result<Vec<u16>, PolicyError> {
    if ports.is_empty() {
        return Err(RuleError::NoPorts(host.to_owned()).into());
    }
    let compiled: BTreeSet<u16> = ports
        .iter()
        .map(|&port| {
            u16::try_from(port)
                .ok()
                .filter(|&p| p != 0)
                .ok_or_else(|| RuleError::InvalidPort {
                    host: host.to_owned(),
                    port,
                })
        })
        .collect::<Result<_, _>>()?;
    Ok(compiled.into_iter().collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::policy::parse;

    fn compile_one(body: &str) -> Result<CompiledPolicy, PolicyError> {
        compile(&parse(&format!("version = 1\n[[allow]]\n{body}")).unwrap())
    }

    #[test]
    fn normalizes_hosts_and_ports() {
        let compiled = compile_one("host = '*.Bücher.Example.'\nports = [443, 80, 443]").unwrap();
        assert_eq!(
            compiled.allow,
            [CompiledRule {
                kind: MatchKind::Subdomain,
                host: "xn--bcher-kva.example".to_owned(),
                ports: Some(vec![80, 443]),
                methods: None,
                paths: None,
            }]
        );
    }

    #[test]
    fn rejects_bad_rules() {
        let cases = [
            ("host = ''", "empty host"),
            ("host = '**'", "malformed wildcard"),
            ("host = '*.'", "malformed wildcard"),
            ("host = '*.com'", "malformed wildcard"),
            ("host = '*.*.a.com'", "malformed wildcard"),
            ("host = 'a.*.com'", "malformed wildcard"),
            ("host = '*a.com'", "malformed wildcard"),
            ("host = '*.0.0.1'", "malformed wildcard"),
            ("host = 'https://a.com'", "invalid host"),
            ("host = 'a.com:443'", "invalid host"),
            ("host = 'a.com'\nports = []", "empty `ports`"),
            ("host = 'a.com'\nports = [0]", "invalid port 0"),
            ("host = 'a.com'\nports = [65536]", "invalid port 65536"),
            ("host = 'a.com'\nports = [-1]", "invalid port -1"),
            ("host = 'a.com'\nmethods = []", "empty `methods`"),
            ("host = 'a.com'\npaths = []", "empty `paths`"),
            ("host = 'a.com'\npaths = ['']", "invalid path"),
            ("host = 'a.com'\npaths = ['a']", "invalid path"),
            ("host = 'a.com'\npaths = ['/a*']", "invalid path"),
            ("host = 'a.com'\npaths = ['/*/a']", "invalid path"),
            ("host = 'a.com'\npaths = ['/a?b']", "invalid path"),
            ("host = 'a.com'\npaths = ['/a%20b']", "invalid path"),
            ("host = 'a.com'\npaths = ['/a/../b']", "invalid path"),
            ("host = 'a.com'\npaths = ['//a']", "invalid path"),
            ("host = 'a.com'\npaths = ['/a//*']", "invalid path"),
            ("host = 'a.com'\nmethods = ['']", "invalid method"),
            ("host = 'a.com'\nmethods = ['GET /']", "invalid method"),
            ("host = 'a.com'\nmethods = ['connect']", "invalid method"),
        ];
        for (body, expected) in cases {
            let message = compile_one(body).unwrap_err().to_string();
            assert!(message.contains(expected), "{body:?}: {message}");
        }
    }

    #[test]
    fn a_bare_wildcard_allows_every_host() {
        let compiled = compile_one("host = '*'").unwrap();
        assert_eq!(compiled.allow[0].kind, MatchKind::Any);
        assert_eq!(compiled.allow[0].ports, Some(vec![443]));
        assert!(compiled.allows_every_host());
        assert!(!compile_one("host = 'a.com'").unwrap().allows_every_host());
    }

    #[test]
    fn a_bare_wildcard_cannot_be_denied() {
        let policy = parse("version = 1\n[[deny]]\nhost = '*'").unwrap();
        let message = compile(&policy).unwrap_err().to_string();
        assert!(message.contains("cannot be in a `deny` rule"), "{message}");
    }

    #[test]
    fn a_deny_without_ports_covers_all_of_them() {
        let compiled = compile(
            &parse("version = 1\n[[deny]]\nhost = 'a.com'\n[[deny]]\nhost = 'b.com'\nports = [80]")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(compiled.deny[0].ports, None);
        assert_eq!(compiled.deny[1].ports, Some(vec![80]));
    }
}
