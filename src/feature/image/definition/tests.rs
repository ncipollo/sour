use std::fs;

use super::*;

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
        ("[[allow]]\nhost = '*'", "malformed wildcard"),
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
    let message = Definition::load(&file).unwrap_err().to_string();
    assert!(message.contains("setup.sh"), "{message}");
    fs::write(dir.path().join("setup.sh"), "echo hi").unwrap();
    assert_eq!(Definition::load(&file).unwrap().steps[0].script, "echo hi");
}
