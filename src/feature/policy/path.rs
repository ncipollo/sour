//! URL paths, in rules and in destinations.
//!
//! A server may read one spelling of a path as another. Rather than guess, anything it could read
//! differently is refused on hosts that have path rules.

use std::collections::BTreeSet;

use crate::feature::policy::{PolicyError, RuleError};

/// The path of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RequestPath {
    /// No path is asked about, as for a `CONNECT`.
    Any,
    /// Percent-decoded, without the query.
    Plain(String),
    Ambiguous,
}

impl RequestPath {
    /// Reads a request target as sent. The query is ignored.
    pub(super) fn parse(target: &str) -> Self {
        let path = target.split_once('?').map_or(target, |(path, _)| path);
        decode(path)
            .filter(|path| is_plain(path))
            .map_or(Self::Ambiguous, Self::Plain)
    }
}

/// Percent-decodes once. `None` for what has no single reading.
fn decode(path: &str) -> Option<String> {
    if !path.bytes().all(|b| b.is_ascii_graphic() && b != b'#') {
        return None;
    }
    let mut parts = path.split('%');
    let mut decoded = parts.next()?.to_owned();
    for part in parts {
        let digits = part.get(..2)?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let byte = u8::from_str_radix(digits, 16).ok()?;
        if byte == b'/' || !byte.is_ascii() {
            return None;
        }
        decoded.push(char::from(byte));
        decoded.push_str(&part[2..]);
    }
    Some(decoded)
}

/// Whether a decoded path has only one reading: no dot segments, repeated slashes, backslashes,
/// `;` parameters, leftover `%` or characters outside printable ASCII.
fn is_plain(path: &str) -> bool {
    let printable = |b: u8| (b' '..=b'~').contains(&b) && !b"\\;%".contains(&b);
    let Some(rest) = path.strip_prefix('/') else {
        return false;
    };
    let segments = rest.strip_suffix('/').unwrap_or(rest);
    path.bytes().all(printable)
        && (rest.is_empty() || segments.split('/').all(|s| !matches!(s, "" | "." | "..")))
}

/// Validates the `paths` of a rule: sorted and without duplicates.
pub(super) fn compile_paths(
    host: &str,
    paths: Option<&[String]>,
) -> Result<Option<Vec<String>>, PolicyError> {
    let Some(paths) = paths else {
        return Ok(None);
    };
    if paths.is_empty() {
        return Err(RuleError::NoPaths(host.to_owned()).into());
    }
    if let Some(path) = paths.iter().find(|path| !is_pattern(path)) {
        return Err(RuleError::InvalidPath(path.clone()).into());
    }
    let sorted: BTreeSet<&String> = paths.iter().collect();
    Ok(Some(sorted.into_iter().cloned().collect()))
}

fn is_pattern(pattern: &str) -> bool {
    let literal = match pattern.strip_suffix("/*") {
        Some(prefix) => &pattern[..=prefix.len()],
        None => pattern,
    };
    is_plain(literal) && !literal.contains(['*', '?', '#'])
}

/// Whether an `allow` pattern covers a decoded path.
pub(super) fn allows(pattern: &str, path: &str) -> bool {
    match pattern.strip_suffix('*') {
        Some(prefix) => path.starts_with(prefix),
        None => path == pattern,
    }
}

/// Whether a `deny` pattern covers a decoded path. Broader than [`allows`], because many servers
/// ignore case or a trailing slash.
pub(super) fn denies(pattern: &str, path: &str) -> bool {
    let pattern = pattern.to_ascii_lowercase();
    let path = path.to_ascii_lowercase();
    let other = match path.strip_suffix('/') {
        Some(trimmed) => trimmed.to_owned(),
        None => format!("{path}/"),
    };
    allows(&pattern, &path) || allows(&pattern, &other)
}
