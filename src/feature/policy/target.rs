use std::str::FromStr;

use crate::feature::policy::PolicyError;
use crate::feature::policy::host::Host;

const DEFAULT_PORT: u16 = 443;

/// A destination typed by a user, as `host` or `host:port`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The normalized ASCII host.
    pub host: String,
    pub port: u16,
}

impl FromStr for Target {
    type Err = PolicyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || PolicyError::InvalidTarget(text.to_owned());
        let (host, port) = split(text).ok_or_else(invalid)?;
        if port == 0 {
            return Err(invalid());
        }
        let host = match Host::parse_unicode(host).ok_or_else(invalid)? {
            Host::Name(name) => name,
            Host::Ip(address) => address.to_string(),
        };
        Ok(Self { host, port })
    }
}

fn split(text: &str) -> Option<(&str, u16)> {
    // More than one colon without brackets is a bare IPv6 address.
    let is_bare_ipv6 = !text.starts_with('[') && text.matches(':').count() > 1;
    match text.rsplit_once(':') {
        Some((host, port)) if !is_bare_ipv6 && !port.ends_with(']') => {
            Some((host, port.parse().ok()?))
        }
        _ => Some((text, DEFAULT_PORT)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hosts_and_ports() {
        let cases = [
            ("Example.com", "example.com", 443),
            ("example.com:80", "example.com", 80),
            ("::1", "::1", 443),
            ("[::1]", "::1", 443),
            ("[::1]:8443", "::1", 8443),
        ];
        for (text, host, port) in cases {
            let target: Target = text.parse().unwrap();
            assert_eq!((target.host.as_str(), target.port), (host, port), "{text}");
        }
    }

    #[test]
    fn rejects_bad_targets() {
        for text in ["", "a.com:", "a.com:0", "a.com:70000", "http://a.com"] {
            assert!(text.parse::<Target>().is_err(), "{text:?}");
        }
    }
}
