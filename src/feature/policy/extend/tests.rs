use std::fs;
use std::os::unix::fs::symlink;

use super::*;
use crate::feature::command::{CommandRunner, SystemRunner};
use crate::feature::policy::{Access, CompiledPolicy, parse};

/// A configuration repository, a local policy that extends it, and a cache.
struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new(base: &str) -> Self {
        let fixture = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        fs::create_dir(fixture.origin()).unwrap();
        fixture.write("sour.toml", "version = 1\npolicy = 'policy.toml'\n");
        fixture.write("policy.toml", base);
        fixture
    }

    fn origin(&self) -> std::path::PathBuf {
        self.dir.path().join("origin")
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.origin().join(name), text).unwrap();
    }

    fn commit(&self) {
        let origin = self.origin();
        let run = |args: &[&str]| {
            let base = [
                "-C",
                origin.to_str().unwrap(),
                "-c",
                "user.name=test",
                "-c",
                "user.email=test@example.com",
                "-c",
                "commit.gpgsign=false",
            ];
            SystemRunner
                .stdout("git", &[&base[..], args].concat())
                .unwrap();
        };
        run(&["init", "--quiet", "--initial-branch=main"]);
        run(&["add", "--all"]);
        run(&["commit", "--quiet", "--allow-empty", "--message", "change"]);
    }

    fn load(&self, local: &str) -> Result<Loaded, PolicyError> {
        self.commit();
        let file = self.dir.path().join("local.toml");
        let url = format!("file://{}", self.origin().display());
        fs::write(&file, format!("version = 1\nextends = '{url}'\n{local}")).unwrap();
        let data = self.dir.path().join("data");
        load_extended(&file, Some(&data), Refresh::Fetch)
    }

    fn compiled(&self, local: &str) -> CompiledPolicy {
        compile(&self.load(local).unwrap().policy).unwrap()
    }

    fn error(&self, local: &str) -> String {
        let error = self.load(local).and_then(|l| compile(&l.policy));
        let message = error.unwrap_err().to_string();
        assert!(!message.contains('\n'), "{message}");
        message
    }
}

fn allows(policy: &CompiledPolicy, host: &str, method: &str) -> bool {
    let access = Access::new(host, 443).with_method(method).unwrap();
    policy.matching_rule(&access).is_some()
}

const BASE: &str = "version = 1
[[allow]]
host = 'api.github.com'
[[allow]]
host = '*.example.com'
[[allow]]
host = 'base.com'
[[deny]]
host = '*.blocked.com'
[env]
A = 'base'
B = 'base'
";

#[test]
fn local_rules_replace_the_base_rules_for_their_host() {
    let fixture = Fixture::new(BASE);
    let policy = fixture.compiled(
        "[[allow]]\nhost = 'API.GitHub.com.'\nmethods = ['GET']\n\
         [[allow]]\nhost = 'a.blocked.com'\n[env]\nB = 'local'\n",
    );
    assert!(allows(&policy, "api.github.com", "GET"));
    assert!(!allows(&policy, "api.github.com", "POST"));
    assert!(allows(&policy, "base.com", "POST"));
    assert!(allows(&policy, "www.example.com", "GET"));
    // A wildcard is a different host from a name under it.
    assert!(!allows(&policy, "a.blocked.com", "GET"));
}

#[test]
fn a_local_deny_replaces_the_base_allow() {
    let fixture = Fixture::new(BASE);
    let loaded = fixture.load("[[deny]]\nhost = 'base.com'\n").unwrap();
    assert_eq!(loaded.policy.env["A"], "base");
    let policy = compile(&loaded.policy).unwrap();
    assert!(!allows(&policy, "base.com", "GET"));
    assert!(loaded.notices()[0].starts_with("using file://"));
}

const INJECTING: &str = "version = 1
[[allow]]
host = 'a.com'
[[inject]]
host = 'a.com'
header = 'X-Key'
value = '${{env:BASE}}'
";

#[test]
fn a_local_wildcard_keeps_the_base_denies_and_injects_nothing_new() {
    let fixture = Fixture::new(BASE);
    let policy = fixture.compiled("[[allow]]\nhost = '*'\n");
    assert!(allows(&policy, "anything.test", "GET"));
    assert!(!allows(&policy, "a.blocked.com", "GET"));
}

#[test]
fn denying_an_injected_host_drops_the_injection_under_a_wildcard() {
    let fixture = Fixture::new(INJECTING);
    let policy = fixture
        .compiled("extends_secrets = true\n[[allow]]\nhost = '*'\n[[deny]]\nhost = 'a.com'\n");
    assert!(policy.inject.is_empty());
}

#[test]
fn a_repository_injects_secrets_only_when_told_it_may() {
    let fixture = Fixture::new(INJECTING);
    assert!(fixture.error("").contains("extends_secrets"));
    let policy = fixture.compiled("extends_secrets = true\n");
    assert_eq!(policy.inject.len(), 1);
}

#[test]
fn local_injections_replace_the_base_ones() {
    let fixture = Fixture::new(INJECTING);
    let local = "extends_secrets = true\n[[inject]]\nhost = 'a.com'\nheader = 'x-key'\n\
                 value = '${{env:LOCAL}}'\n";
    let loaded = fixture.load(local).unwrap();
    assert_eq!(loaded.policy.inject.len(), 1);
    assert_eq!(loaded.policy.inject[0].header, "x-key");
}

#[test]
fn denying_an_injected_host_drops_the_injection_and_says_so() {
    let fixture = Fixture::new(INJECTING);
    let loaded = fixture
        .load("extends_secrets = true\n[[deny]]\nhost = 'a.com'\n")
        .unwrap();
    assert!(compile(&loaded.policy).unwrap().inject.is_empty());
    assert!(loaded.notices()[1].contains("not injecting into a.com"));
}

#[test]
fn the_base_may_include_only_its_own_files() {
    let fixture = Fixture::new("version = 1\ninclude = ['more.toml']\n");
    fixture.write("more.toml", "version = 1\n[[allow]]\nhost = 'm.com'\n");
    assert!(allows(&fixture.compiled(""), "m.com", "GET"));

    let outside = fixture.dir.path().join("outside.toml");
    fs::write(&outside, "version = 1\n").unwrap();
    fs::remove_file(fixture.origin().join("more.toml")).unwrap();
    symlink(&outside, fixture.origin().join("more.toml")).unwrap();
    assert!(fixture.error("").contains("outside"));
}

#[test]
fn only_the_local_file_can_extend() {
    for base in [
        "version = 1\nextends = 'a/b'\n",
        "version = 1\nextends_secrets = true\n",
    ] {
        let error = Fixture::new(base).error("");
        assert!(error.contains("can use `extends`"), "{error}");
    }
    let unmerged = parse("version = 1\nextends = 'a/b'").unwrap();
    assert!(compile(&unmerged).is_err());
}

#[test]
fn mistakes_in_the_base_name_its_file() {
    let fixture = Fixture::new("version = 1\n[[allow]]\nhost = '**'\n");
    let error = fixture.error("");
    assert!(
        error.contains("policy.toml") && error.contains("wildcard"),
        "{error}"
    );
}
