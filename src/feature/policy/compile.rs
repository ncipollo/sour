use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::feature::policy::env::check_env;
use crate::feature::policy::host::Host;
use crate::feature::policy::inject::compile_injections;
use crate::feature::policy::{CompiledInjection, Policy, PolicyError, Rule, VERSION};

/// A validated, normalized policy. Serialized as JSON, it is the contract with proxy backends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledPolicy {
    pub version: i64,
    pub allow: Vec<CompiledRule>,
    /// The values are not part of this: see [`crate::feature::secrets`].
    pub inject: Vec<CompiledInjection>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledRule {
    #[serde(rename = "match")]
    pub kind: MatchKind,
    /// The normalized name or address. For [`MatchKind::Subdomain`], the part after `*.`.
    pub host: String,
    pub ports: Vec<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchKind {
    Exact,
    Subdomain,
    Ip,
}

/// Validates every rule and normalizes it.
pub fn compile(policy: &Policy) -> Result<CompiledPolicy, PolicyError> {
    if policy.version != VERSION {
        return Err(PolicyError::UnsupportedVersion(policy.version.to_string()));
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
        allow,
    })
}

fn compile_rule(rule: &Rule) -> Result<CompiledRule, PolicyError> {
    let (kind, host) = compile_host(&rule.host)?;
    Ok(CompiledRule {
        kind,
        host,
        ports: compile_ports(rule)?,
    })
}

pub(super) fn compile_host(pattern: &str) -> Result<(MatchKind, String), PolicyError> {
    if pattern.is_empty() {
        return Err(PolicyError::EmptyHost);
    }
    if let Some(suffix) = pattern.strip_prefix("*.") {
        return match Host::parse_unicode(suffix) {
            Some(Host::Name(name)) if name.contains('.') => Ok((MatchKind::Subdomain, name)),
            _ => Err(PolicyError::InvalidWildcard(pattern.to_owned())),
        };
    }
    if pattern.contains('*') {
        return Err(PolicyError::InvalidWildcard(pattern.to_owned()));
    }
    match Host::parse_unicode(pattern) {
        Some(Host::Name(name)) => Ok((MatchKind::Exact, name)),
        Some(Host::Ip(address)) => Ok((MatchKind::Ip, address.to_string())),
        None => Err(PolicyError::InvalidHost(pattern.to_owned())),
    }
}

fn compile_ports(rule: &Rule) -> Result<Vec<u16>, PolicyError> {
    if rule.ports.is_empty() {
        return Err(PolicyError::NoPorts(rule.host.clone()));
    }
    let ports: BTreeSet<u16> =
        rule.ports
            .iter()
            .map(|&port| {
                u16::try_from(port).ok().filter(|&p| p != 0).ok_or_else(|| {
                    PolicyError::InvalidPort {
                        host: rule.host.clone(),
                        port,
                    }
                })
            })
            .collect::<Result<_, _>>()?;
    Ok(ports.into_iter().collect())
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
                ports: vec![80, 443],
            }]
        );
    }

    #[test]
    fn rejects_bad_rules() {
        let cases = [
            ("host = ''", "empty host"),
            ("host = '*'", "malformed wildcard"),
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
        ];
        for (body, expected) in cases {
            let message = compile_one(body).unwrap_err().to_string();
            assert!(message.contains(expected), "{body:?}: {message}");
        }
    }
}
