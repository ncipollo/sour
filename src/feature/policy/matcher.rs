use crate::feature::policy::host::Host;
use crate::feature::policy::method::request_method;
use crate::feature::policy::path::{self, RequestPath};
use crate::feature::policy::{CompiledPolicy, CompiledRule, MatchKind, PolicyError};

/// What a client asks to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Access {
    /// The ASCII host as it appears on the wire.
    pub host: String,
    pub port: u16,
    /// Uppercase. `None` asks whether any method could be allowed, as a `CONNECT` does.
    method: Option<String>,
    path: RequestPath,
}

impl Access {
    pub fn new(host: &str, port: u16) -> Self {
        Self {
            host: host.to_owned(),
            port,
            method: None,
            path: RequestPath::Any,
        }
    }

    pub fn with_method(mut self, method: &str) -> Result<Self, PolicyError> {
        self.method = request_method(method)?;
        Ok(self)
    }

    /// Takes the request target as sent; its query is ignored.
    pub fn with_path(mut self, target: &str) -> Self {
        self.path = RequestPath::parse(target);
        self
    }
}

impl CompiledPolicy {
    /// Returns the first rule that allows the access, or `None` to deny it. A matching `deny`
    /// rule beats every `allow` rule.
    pub fn matching_rule(&self, access: &Access) -> Option<&CompiledRule> {
        let host = Host::parse(&access.host)?;
        let reaches = |rule: &&CompiledRule| rule.reaches(&host, access.port);
        let path = match &access.path {
            RequestPath::Any => None,
            RequestPath::Plain(path) => Some(path.as_str()),
            RequestPath::Ambiguous => {
                let mut rules = self.allow.iter().chain(&self.deny).filter(reaches);
                if rules.any(|rule| rule.paths.is_some()) {
                    return None;
                }
                None
            }
        };
        let denies: Vec<&CompiledRule> = self
            .deny
            .iter()
            .filter(reaches)
            .filter(|rule| rule.denies_path(path))
            .collect();
        if denies.iter().any(|rule| rule.methods.is_none()) {
            return None;
        }
        let method = access.method.as_ref();
        self.allow
            .iter()
            .filter(reaches)
            .find(|rule| rule.allows_path(path) && rule.allows_method(method, &denies))
    }
}

impl CompiledRule {
    /// Whether the rule is about this host and port.
    fn reaches(&self, host: &Host, port: u16) -> bool {
        let listed = self.ports.as_ref().is_none_or(|p| p.contains(&port));
        listed && self.covers(host)
    }

    fn names_method(&self, method: &String) -> bool {
        self.methods.as_ref().is_some_and(|m| m.contains(method))
    }

    /// Whether an `allow` rule permits the method, or without one, any method that is left.
    fn allows_method(&self, method: Option<&String>, denies: &[&CompiledRule]) -> bool {
        let denied = |method: &String| denies.iter().any(|rule| rule.names_method(method));
        match (method, &self.methods) {
            (Some(method), None) => !denied(method),
            (Some(method), Some(_)) => self.names_method(method) && !denied(method),
            (None, None) => true,
            (None, Some(methods)) => !methods.iter().all(denied),
        }
    }

    fn allows_path(&self, path: Option<&str>) -> bool {
        match (&self.paths, path) {
            (Some(patterns), Some(path)) => patterns.iter().any(|p| path::allows(p, path)),
            _ => true,
        }
    }

    /// Without a path, only a `deny` rule for every path counts.
    fn denies_path(&self, path: Option<&str>) -> bool {
        match (&self.paths, path) {
            (None, _) => true,
            (Some(patterns), Some(path)) => patterns.iter().any(|p| path::denies(p, path)),
            (Some(_), None) => false,
        }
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
        method: Option<String>,
        path: Option<String>,
        allowed: bool,
    }

    fn check_fixture(toml: &str, compiled_json: &str, vectors_json: &str) {
        let compiled = compile(&parse(toml).unwrap()).unwrap();
        let expected: CompiledPolicy = serde_json::from_str(compiled_json).unwrap();
        assert_eq!(compiled, expected);
        let vectors: Vec<Vector> = serde_json::from_str(vectors_json).unwrap();
        for v in vectors {
            let mut access = Access::new(&v.host, v.port);
            if let Some(method) = &v.method {
                access = access.with_method(method).unwrap();
            }
            if let Some(path) = &v.path {
                access = access.with_path(path);
            }
            let allowed = compiled.matching_rule(&access).is_some();
            assert_eq!(allowed, v.allowed, "{access:?}");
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
        fixture!("methods");
        fixture!("paths");
    }

    #[test]
    fn empty_policy_denies_everything() {
        fixture!("empty");
    }
}
