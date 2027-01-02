//! Merging the files a policy includes into it.

use std::collections::BTreeMap;
use std::mem;
use std::path::{Path, PathBuf};

use crate::feature::policy::compile::check_rules;
use crate::feature::policy::load::read;
use crate::feature::policy::{EnvError, Policy, PolicyError};

/// Turns the path of an included file into the one to read, or refuses it.
pub(super) type Resolve<'a> = &'a dyn Fn(&Path) -> Result<PathBuf, PolicyError>;

/// Adds the included files to the top policy. Each file is checked on its own first, so that an
/// error names the file it is in.
pub(super) fn merge(mut top: Policy, path: &Path, resolve: Resolve) -> Result<Policy, PolicyError> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let include = mem::take(&mut top.include);
    prepare(&mut top, path)?;
    let mut env_files: BTreeMap<String, PathBuf> = top
        .env
        .keys()
        .map(|name| (name.clone(), path.to_owned()))
        .collect();
    for name in &include {
        let file = resolve(&folder.join(name))?;
        let part = read_included(&file)?;
        for (name, value) in part.env {
            if let Some(first) = env_files.insert(name.clone(), file.clone()) {
                let error = EnvError::Duplicate { name, first };
                return Err(PolicyError::in_file(&file, error.into()));
            }
            top.env.insert(name, value);
        }
        top.allow.extend(part.allow);
        top.deny.extend(part.deny);
        top.inject.extend(part.inject);
    }
    Ok(top)
}

/// The files that the policy file at `path` includes, if it can be read. A file that cannot be
/// read or parsed names none.
pub fn included_files(path: &Path) -> Vec<PathBuf> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let names = read(path).map(|policy| policy.include);
    names
        .unwrap_or_default()
        .iter()
        .map(|name| folder.join(name))
        .collect()
}

fn read_included(file: &Path) -> Result<Policy, PolicyError> {
    let mut part = read(file).map_err(|error| match error {
        // Already names the file.
        PolicyError::Read { .. } => error,
        other => PolicyError::in_file(file, other),
    })?;
    if !part.include.is_empty() {
        return Err(PolicyError::in_file(file, PolicyError::NestedInclude));
    }
    if part.extends.is_some() || part.extends_secrets {
        return Err(PolicyError::in_file(file, PolicyError::NestedExtends));
    }
    prepare(&mut part, file)?;
    Ok(part)
}

pub(super) fn prepare(policy: &mut Policy, file: &Path) -> Result<(), PolicyError> {
    check_rules(policy).map_err(|error| PolicyError::in_file(file, error))?;
    for injection in &mut policy.inject {
        injection.file = Some(file.to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::feature::policy::{compile, load, parse};

    const RULES: &str = "version = 1\n[[allow]]\nhost = 'a.com'\n";
    const INJECT: &str = "[[inject]]\nhost = 'a.com'\nheader = 'X-Key'\nvalue = '${{env:KEY}}'\n";

    fn message(top: &str, files: &[(&str, &str)]) -> String {
        let folder = tempfile::tempdir().unwrap();
        for (name, text) in files.iter().chain(&[("top.toml", top)]) {
            fs::write(folder.path().join(name), text).unwrap();
        }
        load(&folder.path().join("top.toml"))
            .and_then(|policy| compile(&policy))
            .unwrap_err()
            .to_string()
    }

    #[test]
    fn errors_name_the_file_they_are_in() {
        let top = "version = 1\ninclude = ['part.toml']\n";
        let cases = [
            ("", "missing `version`"),
            ("version = 2", "unsupported policy version 2"),
            ("version = 1\n[[allow", "line 2"),
            ("version = 1\ninclude = ['x.toml']", "cannot include others"),
            (
                "version = 1\n[[deny]]\nhost = '*'",
                "cannot be in a `deny` rule",
            ),
            (
                "version = 1\n[env]\n'1' = ''",
                "invalid environment variable",
            ),
            (&format!("version = 1\n{INJECT}"), "no `allow` rule"),
        ];
        for (part, expected) in cases {
            let message = message(top, &[("part.toml", part)]);
            assert!(message.contains(expected), "{part:?}: {message}");
            assert!(message.contains("part.toml"), "{message}");
            assert!(!message.contains('\n'), "{message}");
        }
    }

    #[test]
    fn errors_in_the_top_file_of_a_split_policy_name_it() {
        let top = "version = 1\ninclude = ['part.toml']\n[[allow]]\nhost = '**'";
        let message = message(top, &[("part.toml", "version = 1")]);
        assert!(message.contains("top.toml"), "{message}");
    }

    #[test]
    fn a_split_policy_compiles_like_a_single_file() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/policy");
        let split = load(&folder.join("include.toml")).unwrap();
        let single = parse(
            r#"
            version = 1
            [[allow]]
            host = "example.com"
            [[allow]]
            host = "*.github.com"
            methods = ["GET"]
            [[allow]]
            host = "api.github.com"
            [[deny]]
            host = "gist.github.com"
            [[inject]]
            host = "api.github.com"
            header = "Authorization"
            value = "Bearer ${{env:GITHUB_TOKEN}}"
            [env]
            A = "1"
            GITHUB_TOKEN = "placeholder"
            "#,
        )
        .unwrap();
        assert_eq!(compile(&split).unwrap(), compile(&single).unwrap());
        assert_eq!(split.env, single.env);
    }

    #[test]
    fn the_files_a_policy_includes_are_found_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let top = folder.path().join("top.toml");
        fs::write(&top, "version = 1\ninclude = ['a.toml', 'sub/b.toml']\n").unwrap();
        assert_eq!(
            included_files(&top),
            [
                folder.path().join("a.toml"),
                folder.path().join("sub/b.toml")
            ]
        );
        fs::write(&top, "version = 1\n[[allow]\n").unwrap();
        assert!(included_files(&top).is_empty());
        assert!(included_files(&folder.path().join("gone.toml")).is_empty());
    }

    #[test]
    fn a_missing_file_is_named() {
        let message = message("version = 1\ninclude = ['gone.toml']", &[]);
        assert!(message.contains("gone.toml"), "{message}");
    }

    #[test]
    fn the_same_variable_or_header_in_two_files_is_an_error() {
        let include = "version = 1\ninclude = ['part.toml']\n";
        let variable = "version = 1\n[env]\nA = 'x'";
        let env = message(
            &format!("{include}[env]\nA = 'y'"),
            &[("part.toml", variable)],
        );
        assert!(env.contains("A is already set"), "{env}");
        assert!(
            env.contains("top.toml") && env.contains("part.toml"),
            "{env}"
        );

        let header = message(
            &format!("{include}[[allow]]\nhost = 'a.com'\n{INJECT}"),
            &[("part.toml", &format!("version = 1\n{INJECT}"))],
        );
        assert!(header.contains("injected twice"), "{header}");
        assert!(header.contains("part.toml"), "{header}");
    }

    #[test]
    fn an_include_that_was_not_loaded_does_not_compile() {
        let policy = parse(&format!("include = ['part.toml']\n{RULES}")).unwrap();
        let message = compile(&policy).unwrap_err().to_string();
        assert!(message.contains("not loaded"), "{message}");
    }
}
