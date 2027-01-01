use std::fs;
use std::path::PathBuf;

use super::*;
use crate::feature::command::{CommandRunner, SystemRunner};

fn load(path: &Path, data_dir: &Path) -> Result<Definition, ImageError> {
    let shared = Shared {
        data_dir: Some(data_dir),
        refresh: Refresh::Fetch,
        commit: None,
        base: None,
    };
    Definition::load(path, &shared)
}

fn text(body: &str) -> String {
    format!("version = 1\nname = \"dev\"\n{body}")
}

fn parsed(body: &str) -> Result<Definition, ImageError> {
    parse(&text(body), &|path| Ok(format!("echo {}", path.display())))
}

#[test]
fn packages_are_installed_before_the_scripts_run() {
    let definition = parsed(
        "flavor = 'xcode'\nos = 'tahoe'\npackages = ['jq', 'python@3.13']\n\
         scripts = ['a.sh', 'b.sh']\n[[allow]]\nhost = 'ghcr.io'",
    )
    .unwrap();
    assert_eq!(definition.name, "dev");
    assert_eq!(definition.flavor, Flavor::Xcode);
    assert_eq!(definition.os, Os::Tahoe);
    assert_eq!(definition.policy.allow[0].host, "ghcr.io");
    let labels: Vec<&str> = definition.steps.iter().map(|s| s.label.as_str()).collect();
    assert_eq!(
        labels,
        ["installing jq, python@3.13", "running a.sh", "running b.sh"]
    );
    assert!(definition.steps[0].script.contains("'python@3.13'"));
}

#[test]
fn defaults_match_the_flags() {
    let definition = parsed("").unwrap();
    assert_eq!(definition.flavor, Flavor::Base);
    assert_eq!(definition.os, Os::GoldenGate);
    assert!(definition.steps.is_empty());
    assert!(definition.policy.allow.is_empty());
}

#[test]
fn rejects_what_it_cannot_apply() {
    let cases = [
        ("packages = ['--head']", "unusable package name"),
        ("packages = ['a b']", "unusable package name"),
        ("packages = ['$(id)']", "unusable package name"),
        ("flavor = 'huge'", "line 3"),
        ("[[inject]]\nhost = 'a.com'", "unknown field `inject`"),
        ("[env]\nA = 'b'", "unknown field `env`"),
        ("[[allow]]\nhost = '**'", "malformed wildcard"),
    ];
    for (body, expected) in cases {
        let message = parsed(body).unwrap_err().to_string();
        assert!(message.contains(expected), "{body:?}: {message}");
    }
    let newer = parse("version = 2\nname = 'a'", &|_| Ok(String::new()));
    assert!(newer.unwrap_err().to_string().contains("version 2"));
}

#[test]
fn scripts_are_found_beside_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("image.toml");
    fs::write(&file, text("scripts = ['setup.sh']")).unwrap();
    let message = load(&file, dir.path()).unwrap_err().to_string();
    assert!(message.contains("setup.sh"), "{message}");
    fs::write(dir.path().join("setup.sh"), "echo hi").unwrap();
    assert_eq!(load(&file, dir.path()).unwrap().steps[0].script, "echo hi");
}

/// Commits everything in `origin`, making it a repository first.
fn commit(origin: &Path) {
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

/// A repository with a definition, and a local file that extends it.
fn extending(base: &str, local: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let origin = dir.path().join("origin");
    fs::create_dir_all(origin.join("img")).unwrap();
    fs::write(
        origin.join("sour.toml"),
        "version = 1\nimage = 'img/image.toml'",
    )
    .unwrap();
    fs::write(origin.join("img/image.toml"), base).unwrap();
    fs::write(origin.join("img/base.sh"), "echo base").unwrap();
    commit(&origin);
    let file = dir.path().join("image.toml");
    let url = format!("file://{}", origin.display());
    let text = format!("version = 1\nextends = '{url}'\n{local}");
    fs::write(&file, text).unwrap();
    fs::write(dir.path().join("local.sh"), "echo local").unwrap();
    (dir, file)
}

const BASE: &str = "version = 1
name = 'base'
flavor = 'xcode'
os = 'tahoe'
packages = ['jq', 'gh']
scripts = ['base.sh']
[[allow]]
host = 'a.com'
[[allow]]
host = 'b.com'
";

#[test]
fn a_local_file_builds_on_the_repository_definition() {
    let (dir, file) = extending(
        BASE,
        "os = 'sonoma'\npackages = ['gh', 'rg']\nscripts = ['local.sh']\n\
         [[allow]]\nhost = 'a.com'\nmethods = ['GET']\n",
    );
    let definition = load(&file, &dir.path().join("data")).unwrap();
    assert_eq!(definition.name, "base");
    assert_eq!(definition.flavor, Flavor::Xcode);
    assert_eq!(definition.os, Os::Sonoma);
    let scripts: Vec<&str> = definition.steps.iter().map(|s| s.script.as_str()).collect();
    assert!(scripts[0].contains("brew install 'jq' 'gh' 'rg'\n"));
    assert_eq!(scripts[1..], ["echo base", "echo local"]);
    let hosts: Vec<&str> = definition.policy.allow.iter().map(|r| &*r.host).collect();
    assert_eq!(hosts, ["b.com", "a.com"]);
}

#[test]
fn a_pinned_commit_is_read_again_after_the_repository_moves_on() {
    let (dir, file) = extending(BASE, "");
    let data = dir.path().join("data");
    let first = load(&file, &data).unwrap().checkout.unwrap();
    let origin = dir.path().join("origin");
    fs::write(origin.join("img/base.sh"), "echo new").unwrap();
    commit(&origin);
    load(&file, &data).unwrap();
    let shared = Shared {
        data_dir: Some(&data),
        refresh: Refresh::Offline,
        commit: Some(first.commit()),
        base: None,
    };
    let again = Definition::load(&file, &shared).unwrap();
    assert_eq!(again.steps.last().unwrap().script, "echo base");
}

#[test]
fn the_base_cannot_extend_or_reach_outside() {
    for (base, expected) in [
        ("version = 1\nextends = 'a/b'", "cannot use `extends`"),
        ("version = 1\nscripts = ['../../local.sh']", "local.sh"),
    ] {
        let (dir, file) = extending(base, "name = 'x'");
        let error = load(&file, &dir.path().join("data")).unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}
