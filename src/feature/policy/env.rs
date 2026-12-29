//! Validation of the `[env]` table.

use std::collections::BTreeMap;

use crate::feature::policy::EnvError;
use crate::feature::policy::PolicyError;

/// Set by the golden image so that traffic goes through the proxy and its certificate is trusted.
const RESERVED: [&str; 9] = [
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "SSL_CERT_FILE",
    "REQUESTS_CA_BUNDLE",
    "NODE_EXTRA_CA_CERTS",
];

/// No error quotes a value, in case a key was put there by mistake.
pub(super) fn check_env(env: &BTreeMap<String, String>) -> Result<(), PolicyError> {
    env.iter().try_for_each(|(name, value)| check(name, value))
}

fn check(name: &str, value: &str) -> Result<(), PolicyError> {
    if !is_name(name) {
        return Err(EnvError::InvalidName(name.to_owned()).into());
    }
    if RESERVED.contains(&name) {
        return Err(EnvError::ReservedName(name.to_owned()).into());
    }
    if value.chars().any(char::is_control) {
        return Err(EnvError::InvalidValue(name.to_owned()).into());
    }
    if value.contains("${{") {
        return Err(EnvError::Reference(name.to_owned()).into());
    }
    Ok(())
}

fn is_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::policy::{compile, parse};

    fn check_toml(entry: &str) -> Result<(), PolicyError> {
        compile(&parse(&format!("version = 1\n[env]\n{entry}"))?)?;
        Ok(())
    }

    #[test]
    fn accepts_literal_values() {
        for entry in [
            "A = 'placeholder'",
            "_b2 = ''",
            r#"C = "it's $(here) \\ ${HOME}""#,
            "PATH = '/opt/bin'",
        ] {
            assert!(check_toml(entry).is_ok(), "{entry}");
        }
    }

    #[test]
    fn rejects_bad_entries_without_quoting_the_value() {
        let cases = [
            ("'' = 'x'", "invalid environment variable name"),
            ("'1A' = 'x'", "invalid environment variable name"),
            ("A-B = 'x'", "invalid environment variable name"),
            ("'A B' = 'x'", "invalid environment variable name"),
            ("'A;id' = 'x'", "invalid environment variable name"),
            ("HTTPS_PROXY = 'x'", "is set by sour"),
            ("no_proxy = 'x'", "is set by sour"),
            ("SSL_CERT_FILE = 'x'", "is set by sour"),
            (r#"A = "hunter2\nb""#, "control character"),
            (r#"A = "hunter2\u0000""#, "control character"),
            ("A = '${{env:hunter2}}'", "literal"),
            ("A = 1", "line 3"),
        ];
        for (entry, expected) in cases {
            let message = check_toml(entry).unwrap_err().to_string();
            assert!(message.contains(expected), "{entry:?}: {message}");
            assert!(!message.contains("hunter2"), "{message}");
        }
    }
}
