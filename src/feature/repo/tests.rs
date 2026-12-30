use std::os::unix::fs::symlink;

use super::*;
use crate::feature::command::SystemRunner;
use crate::feature::command::fake::FakeRunner;

/// A repository on disk, and a cache for it.
struct Fixture {
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        fs::create_dir(fixture.origin()).unwrap();
        fixture.git(&["init", "--quiet", "--initial-branch=main"]);
        fixture.commit("sour.toml", "version = 1\npolicy = 'policy.toml'\n");
        fixture.commit("policy.toml", "version = 1\n");
        fixture
    }

    fn origin(&self) -> PathBuf {
        self.dir.path().join("origin")
    }

    fn git(&self, args: &[&str]) -> String {
        let origin = self.origin();
        let base = [
            "-C",
            origin.to_str().unwrap(),
            "-c",
            "user.name=test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
        ];
        SystemRunner
            .stdout("git", &[&base[..], args].concat())
            .unwrap()
    }

    fn commit(&self, name: &str, contents: &str) {
        fs::write(self.origin().join(name), contents).unwrap();
        self.save();
    }

    fn save(&self) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", "change"]);
    }

    fn checkout(&self, suffix: &str, refresh: Refresh) -> Result<Checkout, RepoError> {
        let url = format!("file://{}{suffix}", self.origin().display());
        let reference = Reference::parse(&url).unwrap();
        Repos::new(&GitRunner, &self.dir.path().join("data")).checkout(&reference, refresh)
    }

    fn policy(&self, suffix: &str) -> String {
        let checkout = self.checkout(suffix, Refresh::Fetch).unwrap();
        fs::read_to_string(checkout.policy_file().unwrap()).unwrap()
    }
}

#[test]
fn a_refresh_picks_up_changes_without_touching_earlier_checkouts() {
    let fixture = Fixture::new();
    let first = fixture.checkout("", Refresh::Fetch).unwrap();
    fixture.commit("policy.toml", "version = 1\n# new\n");
    let second = fixture.checkout("", Refresh::Fetch).unwrap();
    assert_ne!(first.commit(), second.commit());
    let old = fs::read_to_string(first.policy_file().unwrap()).unwrap();
    assert_eq!(old, "version = 1\n");
    assert!(fixture.policy("").contains("new"));
}

#[test]
fn offline_uses_only_what_is_cached() {
    let fixture = Fixture::new();
    let missing = fixture.checkout("", Refresh::Offline).unwrap_err();
    assert!(missing.to_string().contains("--offline"), "{missing}");
    let cached = fixture.checkout("", Refresh::Fetch).unwrap();
    fixture.commit("policy.toml", "version = 1\n# new\n");
    let offline = fixture.checkout("", Refresh::Offline).unwrap();
    assert_eq!(offline.commit(), cached.commit());
}

#[test]
fn a_failed_refresh_is_an_error() {
    let fixture = Fixture::new();
    fixture.checkout("", Refresh::Fetch).unwrap();
    fs::remove_dir_all(fixture.origin()).unwrap();
    let error = fixture.checkout("", Refresh::Fetch).unwrap_err();
    assert!(error.to_string().starts_with("cannot fetch"), "{error}");
    assert!(fixture.checkout("", Refresh::Offline).is_ok());
}

#[test]
fn a_ref_pins_a_tag_branch_or_commit() {
    let fixture = Fixture::new();
    fixture.git(&["tag", "--annotate", "--message", "v1", "v1"]);
    fixture.git(&["branch", "stable"]);
    let commit = fixture.git(&["rev-parse", "HEAD"]).trim().to_owned();
    fixture.commit("policy.toml", "version = 1\n# new\n");
    for revision in ["v1", "stable", &commit] {
        let checkout = fixture
            .checkout(&format!("#{revision}"), Refresh::Fetch)
            .unwrap();
        assert_eq!(checkout.commit(), commit, "{revision}");
    }
    let error = fixture.checkout("#nope", Refresh::Fetch).unwrap_err();
    assert!(error.to_string().contains("nope"), "{error}");
}

#[test]
fn follows_a_new_default_branch_and_drops_removed_files() {
    let fixture = Fixture::new();
    fixture.commit("extra", "x");
    fixture.checkout("", Refresh::Fetch).unwrap();
    fixture.git(&["checkout", "--quiet", "-b", "next"]);
    fs::remove_file(fixture.origin().join("extra")).unwrap();
    fixture.save();
    let checkout = fixture.checkout("", Refresh::Fetch).unwrap();
    assert!(!checkout.root().join("extra").exists());
}

#[test]
fn nothing_outside_the_checkout_can_be_read() {
    let fixture = Fixture::new();
    let secret = fixture.dir.path().join("secret");
    fs::write(&secret, "key").unwrap();
    symlink(&secret, fixture.origin().join("link")).unwrap();
    fixture.save();
    let checkout = fixture.checkout("", Refresh::Fetch).unwrap();
    for path in ["link", "../../../../secret", secret.to_str().unwrap()] {
        assert!(checkout.confine(Path::new(path)).is_err(), "{path}");
    }
    assert!(checkout.confine(Path::new("policy.toml")).is_ok());
    fixture.commit("sour.toml", "version = 1\npolicy = 'link'\n");
    let checkout = fixture.checkout("", Refresh::Fetch).unwrap();
    let error = checkout.policy_file().unwrap_err().to_string();
    assert!(error.contains("outside"), "{error}");
}

#[test]
fn says_what_is_wrong_with_the_entry_file() {
    let fixture = Fixture::new();
    let cases = [
        ("policy = 'a'", "missing `version`"),
        ("version = 2\nnew = 1", "unsupported version 2"),
        ("version = 1\npolices = 'a'", "unknown field"),
        ("version = 1", "names no `policy` file"),
        ("version = 1\npolicy = 'absent.toml'", "absent.toml"),
    ];
    for (text, expected) in cases {
        fixture.commit("sour.toml", text);
        let checkout = fixture.checkout("", Refresh::Fetch).unwrap();
        let error = checkout.policy_file().unwrap_err().to_string();
        assert!(error.contains(expected), "{text:?}: {error}");
        assert!(!error.contains('\n'), "{error}");
    }
}

#[test]
fn references_are_github_names_or_clone_urls() {
    let named = Reference::parse("owner/repo#v1").unwrap();
    assert_eq!(named.url(), "https://github.com/owner/repo.git");
    assert_eq!(named.to_string(), "owner/repo#v1");
    for url in [
        "https://example.com/a/b.git",
        "ssh://git@example.com/a/b",
        "git@example.com:a/b.git",
        "file:///tmp/repo",
    ] {
        assert_eq!(Reference::parse(url).unwrap().url(), url);
    }
    for bad in [
        "",
        "repo",
        "a/b/c",
        "../repo",
        "-a/b",
        "ext::sh -c id",
        "git@host::cmd",
        "http://example.com/a",
        "https://",
        "owner/repo#",
        "owner/repo#-x",
        "owner/repo#a b",
        "--upload-pack=id",
    ] {
        assert!(Reference::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn passwords_in_urls_are_not_shown() {
    let reference = Reference::parse("https://user:hunter2@example.com/a.git").unwrap();
    assert!(!reference.to_string().contains("hunter2"));
    assert!(!reference.key().contains("hunter2"));
    let error = Reference::parse("http://u:hunter2@example.com/a").unwrap_err();
    assert!(!error.to_string().contains("hunter2"), "{error}");
}

#[test]
fn github_names_are_cloned_with_gh_and_fall_back_to_git() {
    let dir = tempfile::tempdir().unwrap();
    let reference = Reference::parse("owner/repo").unwrap();
    let into = dir
        .path()
        .join("repos")
        .join(reference.key())
        .join("git.partial");
    let with_gh = format!(
        "gh repo clone owner/repo {} -- --mirror --quiet",
        into.display()
    );
    let runner = FakeRunner::default()
        .succeeds("gh --version", "gh 2")
        .fails(&with_gh, "not logged in");
    let result = Repos::new(&runner, dir.path()).checkout(&reference, Refresh::Fetch);
    assert!(result.is_err());
    let calls = runner.calls();
    assert!(
        calls[1].starts_with("gh repo clone owner/repo "),
        "{calls:?}"
    );
    assert!(
        calls[2].contains("clone --mirror --quiet -- https://github.com/owner/repo.git"),
        "{calls:?}"
    );
}
