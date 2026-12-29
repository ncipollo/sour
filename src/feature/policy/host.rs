use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const MAX_NAME_LENGTH: usize = 253;
const MAX_LABEL_LENGTH: usize = 63;

/// A destination host in its normalized form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Host {
    Name(String),
    Ip(IpAddr),
}

impl Host {
    /// Normalizes an ASCII host as it appears on the wire. Anything unusual is rejected, so that
    /// it can never match a rule.
    pub(crate) fn parse(host: &str) -> Option<Self> {
        if let Some(inner) = host.strip_prefix('[') {
            let address: Ipv6Addr = inner.strip_suffix(']')?.parse().ok()?;
            return Some(Self::Ip(address.into()));
        }
        if let Ok(address) = host.parse::<Ipv6Addr>() {
            return Some(Self::Ip(address.into()));
        }
        let name = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
        if !is_valid_name(&name) {
            return None;
        }
        // Resolvers read names ending in a number (`127.1`, `0x7f000001`) as IPv4 addresses.
        if ends_in_number(&name) {
            return name.parse::<Ipv4Addr>().ok().map(|ip| Self::Ip(ip.into()));
        }
        Some(Self::Name(name))
    }

    /// Like [`Host::parse`], but first converts an internationalized name to punycode.
    pub(crate) fn parse_unicode(host: &str) -> Option<Self> {
        if host.is_ascii() {
            return Self::parse(host);
        }
        Self::parse(&idna::domain_to_ascii(host).ok()?)
    }
}

fn is_valid_name(name: &str) -> bool {
    name.len() <= MAX_NAME_LENGTH && name.split('.').all(is_valid_label)
}

fn is_valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= MAX_LABEL_LENGTH
        && label
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn ends_in_number(name: &str) -> bool {
    let last = name.rsplit('.').next().unwrap_or(name);
    match last.strip_prefix("0x") {
        Some(hex) => hex.bytes().all(|b| b.is_ascii_hexdigit()),
        None => last.bytes().all(|b| b.is_ascii_digit()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(host: &str) -> Option<Host> {
        Some(Host::Name(host.to_owned()))
    }

    #[test]
    fn normalizes_case_and_one_trailing_dot() {
        assert_eq!(Host::parse("GitHub.COM."), name("github.com"));
        assert_eq!(Host::parse("github.com.."), None);
    }

    #[test]
    fn rejects_unusual_hosts() {
        let long_label = "a".repeat(64);
        for host in [
            "",
            ".",
            "a..b",
            "a b",
            "a%2eb",
            "user@host",
            "host:443",
            "*.a.com",
            "bücher.example",
            "[1.2.3.4]",
            "fe80::1%en0",
            long_label.as_str(),
        ] {
            assert_eq!(Host::parse(host), None, "{host:?}");
        }
    }

    #[test]
    fn numeric_names_must_be_dotted_quads() {
        for host in [
            "127.1",
            "2130706433",
            "0x7f000001",
            "a.1",
            "010.0.0.1",
            "1.2.3.256",
        ] {
            assert_eq!(Host::parse(host), None, "{host:?}");
        }
        assert!(matches!(Host::parse("127.0.0.1"), Some(Host::Ip(_))));
    }

    #[test]
    fn ipv6_compares_by_address() {
        assert_eq!(Host::parse("[0:0:0:0:0:0:0:1]"), Host::parse("::1"));
    }

    #[test]
    fn unicode_names_become_punycode() {
        assert_eq!(
            Host::parse_unicode("Bücher.example"),
            name("xn--bcher-kva.example")
        );
    }
}
