//! Validation of `[[inject]]` rules.

use serde::{Deserialize, Serialize};

use crate::feature::policy::InjectError;
use crate::feature::policy::compile::compile_host;
use crate::feature::policy::host::Host;
use crate::feature::policy::token::is_token;
use crate::feature::policy::{CompiledRule, Injection, MatchKind, PolicyError};

/// Headers that frame the message or choose its destination, besides any `Proxy-*`.
const RESERVED_HEADERS: [&str; 8] = [
    "host",
    "content-length",
    "connection",
    "keep-alive",
    "transfer-encoding",
    "te",
    "trailer",
    "upgrade",
];

/// Where a value is injected. Proxy backends get the value itself separately.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompiledInjection {
    /// The normalized name or address.
    pub host: String,
    pub header: String,
}

/// Keeps the order of the rules, which pairs each with its resolved value.
pub(super) fn compile_injections(
    rules: &[Injection],
    allow: &[CompiledRule],
) -> Result<Vec<CompiledInjection>, PolicyError> {
    let mut compiled: Vec<CompiledInjection> = Vec::with_capacity(rules.len());
    for rule in rules {
        let next = compile_injection(rule, allow).map_err(|error| locate(rule, error))?;
        let duplicate = compiled
            .iter()
            .any(|seen| seen.host == next.host && seen.header.eq_ignore_ascii_case(&next.header));
        if duplicate {
            let error = InjectError::Duplicate {
                host: next.host,
                header: next.header,
            };
            return Err(locate(rule, error.into()));
        }
        compiled.push(next);
    }
    Ok(compiled)
}

fn locate(rule: &Injection, error: PolicyError) -> PolicyError {
    match &rule.file {
        Some(file) => PolicyError::in_file(file, error),
        None => error,
    }
}

fn compile_injection(
    rule: &Injection,
    allow: &[CompiledRule],
) -> Result<CompiledInjection, PolicyError> {
    Ok(CompiledInjection {
        host: compile_exact_host(&rule.host, allow)?,
        header: compile_header(&rule.header)?,
    })
}

// A wildcard could hand a key to a subdomain someone else controls.
fn compile_exact_host(pattern: &str, allow: &[CompiledRule]) -> Result<String, PolicyError> {
    let (kind, host) = compile_host(pattern)?;
    if kind != MatchKind::Exact && kind != MatchKind::Ip {
        return Err(InjectError::Wildcard(pattern.to_owned()).into());
    }
    let allowed = Host::parse(&host).is_some_and(|host| allow.iter().any(|r| r.names(&host)));
    if !allowed {
        return Err(InjectError::NotAllowed(host).into());
    }
    Ok(host)
}

fn compile_header(header: &str) -> Result<String, PolicyError> {
    if !is_token(header) {
        return Err(InjectError::InvalidHeader(header.to_owned()).into());
    }
    let lower = header.to_ascii_lowercase();
    if lower.starts_with("proxy-") || RESERVED_HEADERS.contains(&lower.as_str()) {
        return Err(InjectError::ReservedHeader(header.to_owned()).into());
    }
    Ok(header.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::policy::InjectError;
    use crate::feature::policy::{CompiledPolicy, compile, parse};

    fn compile_with(injections: &[(&str, &str)]) -> Result<CompiledPolicy, PolicyError> {
        let mut text = "version = 1\n\
            [[allow]]\nhost = 'api.example.com'\n\
            [[allow]]\nhost = '*.example.org'\n\
            [[allow]]\nhost = '203.0.113.7'\n"
            .to_owned();
        for (host, header) in injections {
            text += &format!(
                "[[inject]]\nhost = '{host}'\nheader = '{header}'\nvalue = '${{{{env:KEY}}}}'\n"
            );
        }
        compile(&parse(&text)?)
    }

    #[test]
    fn accepts_exact_allowed_hosts() {
        let compiled = compile_with(&[
            ("API.Example.com.", "Authorization"),
            ("a.example.org", "X-Api-Key"),
            ("203.0.113.7", "X-Api-Key"),
        ])
        .unwrap();
        let hosts: Vec<_> = compiled.inject.iter().map(|i| i.host.as_str()).collect();
        assert_eq!(hosts, ["api.example.com", "a.example.org", "203.0.113.7"]);
    }

    #[test]
    fn rejects_bad_rules() {
        let cases = [
            (("*.example.org", "X-Key"), "name one exact host"),
            (("example.org", "X-Key"), "no `allow` rule"),
            (("other.test", "X-Key"), "no `allow` rule"),
            (("a b", "X-Key"), "invalid host"),
            (("api.example.com", ""), "invalid header name"),
            (("api.example.com", "X Key"), "invalid header name"),
            (("api.example.com", ":authority"), "invalid header name"),
            (("api.example.com", "Host"), "cannot be injected"),
            (("api.example.com", "content-length"), "cannot be injected"),
            (
                ("api.example.com", "Proxy-Authorization"),
                "cannot be injected",
            ),
        ];
        for (rule, expected) in cases {
            let message = compile_with(&[rule]).unwrap_err().to_string();
            assert!(message.contains(expected), "{rule:?}: {message}");
        }
    }

    #[test]
    fn a_bare_wildcard_does_not_name_a_host_to_inject_into() {
        let text = "version = 1\n[[allow]]\nhost = '*'\n\
            [[inject]]\nhost = 'a.com'\nheader = 'X'\nvalue = '${{env:KEY}}'\n";
        let message = compile(&parse(text).unwrap()).unwrap_err().to_string();
        assert!(message.contains("no `allow` rule"), "{message}");
    }

    #[test]
    fn rejects_the_same_header_twice_for_a_host() {
        let error = compile_with(&[
            ("api.example.com", "Authorization"),
            ("API.example.com", "authorization"),
        ])
        .unwrap_err();
        assert!(matches!(
            error,
            PolicyError::Inject(InjectError::Duplicate { .. })
        ));
    }

    #[test]
    fn a_bad_value_is_reported_with_its_line_and_not_quoted() {
        let text = "version = 1\n[[inject]]\nhost = 'a.com'\nheader = 'X'\nvalue = 'hunter2'\n";
        let message = parse(text).unwrap_err().to_string();
        assert!(message.contains("line 5"), "{message}");
        assert!(message.contains("must refer to a secret"), "{message}");
        assert!(!message.contains("hunter2"), "{message}");
    }
}
