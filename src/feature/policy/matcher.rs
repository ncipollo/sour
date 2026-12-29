use crate::feature::policy::host::Host;
use crate::feature::policy::{CompiledPolicy, CompiledRule, MatchKind};

impl CompiledPolicy {
    /// Returns the first rule that allows the destination, or `None` to deny it. A matching
    /// `deny` rule beats every `allow` rule.
    ///
    /// `host` is the ASCII host as it appears on the wire.
    pub fn matching_rule(&self, host: &str, port: u16) -> Option<&CompiledRule> {
        let host = Host::parse(host)?;
        if self.deny.iter().any(|rule| rule.matches(&host, port)) {
            return None;
        }
        self.allow.iter().find(|rule| rule.matches(&host, port))
    }
}

impl CompiledRule {
    fn matches(&self, host: &Host, port: u16) -> bool {
        let listed = self.ports.as_ref().is_none_or(|p| p.contains(&port));
        listed && self.covers(host)
    }

    pub(super) fn covers(&self, host: &Host) -> bool {
        match (self.kind, host) {
            (MatchKind::Exact, Host::Name(name)) => *name == self.host,
            (MatchKind::Subdomain, Host::Name(name)) => name
                .strip_suffix(&self.host)
                .is_some_and(|prefix| prefix.ends_with('.')),
            (MatchKind::Ip, Host::Ip(address)) => self.host.parse() == Ok(*address),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;
    use crate::feature::policy::{compile, parse};

    #[derive(Deserialize)]
    struct Vector {
        host: String,
        port: u16,
        allowed: bool,
    }

    fn check_fixture(toml: &str, compiled_json: &str, vectors_json: &str) {
        let compiled = compile(&parse(toml).unwrap()).unwrap();
        let expected: CompiledPolicy = serde_json::from_str(compiled_json).unwrap();
        assert_eq!(compiled, expected);
        let vectors: Vec<Vector> = serde_json::from_str(vectors_json).unwrap();
        for v in vectors {
            let allowed = compiled.matching_rule(&v.host, v.port).is_some();
            assert_eq!(allowed, v.allowed, "{:?} port {}", v.host, v.port);
        }
    }

    macro_rules! fixture {
        ($name:literal) => {
            check_fixture(
                include_str!(concat!("../../../fixtures/policy/", $name, ".toml")),
                include_str!(concat!(
                    "../../../fixtures/policy/",
                    $name,
                    ".compiled.json"
                )),
                include_str!(concat!("../../../fixtures/policy/", $name, ".vectors.json")),
            )
        };
    }

    #[test]
    fn matches_the_shared_vectors() {
        fixture!("basic");
        fixture!("inject");
        fixture!("deny");
    }

    #[test]
    fn empty_policy_denies_everything() {
        fixture!("empty");
    }
}
