use std::fs;
use std::path::Path;

use crate::feature::policy::include::merge;
use crate::feature::policy::{Policy, PolicyError, VERSION};

/// Reads a policy file and the files it includes. Hosts and ports are validated by [`compile`].
///
/// [`compile`]: crate::feature::policy::compile
pub fn load(path: &Path) -> Result<Policy, PolicyError> {
    let policy = read(path)?;
    if policy.include.is_empty() {
        return Ok(policy);
    }
    merge(policy, path, &|file| Ok(file.to_owned()))
}

pub(super) fn read(path: &Path) -> Result<Policy, PolicyError> {
    let text = fs::read_to_string(path).map_err(|source| PolicyError::Read {
        path: path.to_owned(),
        source,
    })?;
    parse(&text)
}

/// Parses the text of a policy file.
pub fn parse(text: &str) -> Result<Policy, PolicyError> {
    check_version(text)?;
    toml::from_str(text).map_err(|error| syntax_error(text, &error))
}

// Runs before the strict parse so that a newer file reports its version, not its new keys.
fn check_version(text: &str) -> Result<(), PolicyError> {
    let table: toml::Table = toml::from_str(text).map_err(|error| syntax_error(text, &error))?;
    match table.get("version") {
        None => Err(PolicyError::MissingVersion),
        Some(toml::Value::Integer(VERSION)) => Ok(()),
        Some(other) => Err(PolicyError::UnsupportedVersion(other.to_string())),
    }
}

fn syntax_error(text: &str, error: &toml::de::Error) -> PolicyError {
    let offset = error.span().map_or(0, |span| span.start);
    let line = text.bytes().take(offset).filter(|&b| b == b'\n').count() + 1;
    PolicyError::Syntax {
        line,
        message: error.message().replace('\n', " "),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str) -> String {
        parse(text).unwrap_err().to_string()
    }

    #[test]
    fn defaults_to_port_443_and_no_rules() {
        assert!(parse("version = 1").unwrap().allow.is_empty());
        let policy = parse("version = 1\n[[allow]]\nhost = 'a.com'").unwrap();
        assert_eq!(policy.allow[0].ports, [443]);
    }

    #[test]
    fn rejects_bad_files_with_one_line_errors() {
        let cases = [
            ("", "missing `version`"),
            ("version = 2\nfuture = true", "unsupported policy version 2"),
            ("version = '1'", "unsupported policy version"),
            ("version = 1\nallow_all = true", "unknown field `allow_all`"),
            (
                "version = 1\n[[allow]]\nhost = 'a.com'\nport = 1",
                "unknown field `port`",
            ),
            (
                "version = 1\n[[allow]]\nports = [1]",
                "missing field `host`",
            ),
            ("version = 1\n[[allow", "line 2"),
        ];
        for (text, expected) in cases {
            let message = message(text);
            assert!(message.contains(expected), "{text:?}: {message}");
            assert!(!message.contains('\n'), "{message}");
        }
    }

    #[test]
    fn missing_file_names_the_path() {
        let error = load(Path::new("/nonexistent/policy.toml")).unwrap_err();
        assert!(error.to_string().contains("/nonexistent/policy.toml"));
    }
}
