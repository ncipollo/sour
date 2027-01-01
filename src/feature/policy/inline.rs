//! A policy written inside another file, and how it is laid over one kept in a file of its own.

use std::path::Path;

use toml::Table;

use crate::feature::policy::extend::overlay;
use crate::feature::policy::include::{merge, prepare};
use crate::feature::policy::{Policy, PolicyError, VERSION};

/// The policy that `table` holds: the keys of a policy file, without `version`. `path` is the file
/// the table is in; what it includes is relative to that file's folder.
pub fn from_table(table: &Table, path: &Path) -> Result<Policy, PolicyError> {
    let mut table = table.clone();
    table.insert("version".to_owned(), toml::Value::Integer(VERSION));
    let policy: Policy =
        toml::Value::Table(table)
            .try_into()
            .map_err(|error: toml::de::Error| {
                PolicyError::Inline(error.message().replace('\n', " "))
            })?;
    if policy.include.is_empty() {
        let mut policy = policy;
        prepare(&mut policy, path)?;
        return Ok(policy);
    }
    merge(policy, path, &|file| Ok(file.to_owned()))
}

/// `top` over `file`. What `top` sets wins, the rules for a host that it names replace the file's
/// rules for that host, and the lists are added together, the file's first. The file's
/// injections into a host that `top` takes over are dropped, as they are for a shared policy.
pub fn layer(file: Policy, mut top: Policy) -> Policy {
    let mut file = file;
    let extends = top.extends.take().or(file.extends.take());
    let extends_secrets = top.extends_secrets || file.extends_secrets;
    let (mut merged, _dropped) = overlay(file, top);
    merged.extends = extends;
    merged.extends_secrets = extends_secrets;
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::policy::parse;

    fn table(text: &str) -> Table {
        text.parse().unwrap()
    }

    fn hosts(policy: &Policy) -> Vec<&str> {
        policy.allow.iter().map(|rule| rule.host.as_str()).collect()
    }

    #[test]
    fn a_table_is_read_as_a_policy() {
        let table = table("[[allow]]\nhost = 'a.com'\n[env]\nA = '1'");
        let policy = from_table(&table, Path::new("sour.toml")).unwrap();
        assert_eq!(hosts(&policy), ["a.com"]);
        assert_eq!(policy.env["A"], "1");
    }

    #[test]
    fn a_table_with_unknown_keys_is_refused() {
        let error = from_table(&table("allow_all = true"), Path::new("sour.toml")).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("unknown field `allow_all`"), "{message}");
        assert!(!message.contains('\n'), "{message}");
    }

    #[test]
    fn inline_rules_replace_the_files_rules_for_the_same_host() {
        let file =
            parse("version = 1\n[[allow]]\nhost = 'a.com'\n[[allow]]\nhost = 'b.com'\n").unwrap();
        let top = from_table(
            &table("[[allow]]\nhost = 'a.com'\nports = [8443]\n[[allow]]\nhost = 'c.com'"),
            Path::new("sour.toml"),
        )
        .unwrap();
        let merged = layer(file, top);
        assert_eq!(hosts(&merged), ["b.com", "a.com", "c.com"]);
        assert_eq!(merged.allow[1].ports, [8443]);
    }

    #[test]
    fn inline_values_win_and_the_rest_come_from_the_file() {
        let file =
            parse("version = 1\nextends = 'owner/repo'\n[env]\nA = 'file'\nB = 'file'\n").unwrap();
        let top = from_table(
            &table("extends_secrets = true\n[env]\nA = 'inline'"),
            Path::new("sour.toml"),
        )
        .unwrap();
        let merged = layer(file, top);
        assert_eq!(merged.extends.unwrap().to_string(), "owner/repo");
        assert!(merged.extends_secrets);
        assert_eq!(merged.env["A"], "inline");
        assert_eq!(merged.env["B"], "file");
    }

    #[test]
    fn inline_extends_beats_the_files() {
        let file = parse("version = 1\nextends = 'owner/one'").unwrap();
        let top = from_table(&table("extends = 'owner/two'"), Path::new("sour.toml")).unwrap();
        assert_eq!(layer(file, top).extends.unwrap().to_string(), "owner/two");
    }
}
