use std::fs;

use super::*;
use crate::feature::image::Flavor;
use crate::feature::policy::compile;

const OFFLINE: Refresh = Refresh::Offline;

/// Writes `files` and a `sour.toml` with `text` into a new folder and loads the config.
fn config(text: &str, files: &[(&str, &str)]) -> (tempfile::TempDir, Config) {
    let folder = tempfile::tempdir().unwrap();
    for (name, body) in files {
        fs::write(folder.path().join(name), body).unwrap();
    }
    let path = folder.path().join("sour.toml");
    fs::write(&path, text).unwrap();
    let config = Config::load(&path).unwrap();
    (folder, config)
}

fn shared() -> Shared<'static> {
    Shared {
        data_dir: None,
        refresh: OFFLINE,
        commit: None,
    }
}

fn hosts(config: &Config) -> Vec<String> {
    let loaded = config.policy(None, OFFLINE).unwrap().unwrap();
    let compiled = compile(&loaded.policy).unwrap();
    compiled
        .allow
        .iter()
        .map(|rule| rule.host.clone())
        .collect()
}

fn invalid(text: &str) -> String {
    let error = Config::parse(text, Path::new("sour.toml")).unwrap_err();
    let message = error.to_string();
    assert!(!message.contains('\n'), "{message}");
    message
}

#[test]
fn an_empty_config_has_no_sections() {
    let (_folder, config) = config("version = 1", &[]);
    assert!(config.policy_section().is_none());
    assert!(config.image_section().is_none());
    assert!(config.policy(None, OFFLINE).unwrap().is_none());
    assert!(config.image(&shared()).unwrap().is_none());
}

#[test]
fn a_bare_string_names_a_file() {
    let (_folder, config) = config(
        "version = 1\npolicy = 'policy.toml'\nimage = 'image.toml'\n",
        &[
            ("policy.toml", "version = 1\n[[allow]]\nhost = 'a.com'\n"),
            (
                "image.toml",
                "version = 1\nname = 'dev'\nflavor = 'xcode'\n",
            ),
        ],
    );
    assert_eq!(hosts(&config), ["a.com"]);
    let image = config.image(&shared()).unwrap().unwrap();
    assert_eq!(image.name, "dev");
    assert_eq!(image.flavor, Flavor::Xcode);
}

#[test]
fn a_section_can_hold_everything_itself() {
    let (_folder, config) = config(
        "version = 1\n[policy]\n[[policy.allow]]\nhost = 'a.com'\n\
         [image]\nname = 'dev'\npackages = ['jq']\n",
        &[],
    );
    assert_eq!(hosts(&config), ["a.com"]);
    let image = config.image(&shared()).unwrap().unwrap();
    assert_eq!(image.name, "dev");
    assert_eq!(image.steps[0].label, "installing jq");
}

#[test]
fn inline_policy_goes_on_top_of_the_file() {
    let (_folder, config) = config(
        "version = 1\n[policy]\nfile = 'policy.toml'\n[[policy.allow]]\nhost = 'b.com'\n\
         [[policy.allow]]\nhost = 'a.com'\nports = [8443]\n",
        &[(
            "policy.toml",
            "version = 1\n[[allow]]\nhost = 'a.com'\n[[allow]]\nhost = 'c.com'\n",
        )],
    );
    assert_eq!(hosts(&config), ["c.com", "b.com", "a.com"]);
}

#[test]
fn inline_image_settings_go_on_top_of_the_file() {
    let (folder, config) = config(
        "version = 1\n[image]\nfile = 'image.toml'\nname = 'mine'\npackages = ['ripgrep']\n\
         scripts = ['own.sh']\n",
        &[
            (
                "image.toml",
                "version = 1\nname = 'theirs'\nos = 'tahoe'\npackages = ['jq']\n\
                 scripts = ['file.sh']\n",
            ),
            ("file.sh", "echo file"),
            ("own.sh", "echo own"),
        ],
    );
    let image = config.image(&shared()).unwrap().unwrap();
    assert_eq!(image.name, "mine");
    assert_eq!(image.os, crate::feature::image::Os::Tahoe);
    let scripts: Vec<&str> = image.steps.iter().map(|s| s.script.as_str()).collect();
    assert_eq!(
        scripts[0],
        "#!/bin/bash\nexport HOMEBREW_NO_AUTO_UPDATE=1 NONINTERACTIVE=1\nbrew install 'jq' 'ripgrep'\n"
    );
    assert_eq!(&scripts[1..], ["echo file", "echo own"]);
    drop(folder);
}

#[test]
fn files_are_found_from_the_configs_folder() {
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir(folder.path().join("shared")).unwrap();
    fs::write(
        folder.path().join("shared/image.toml"),
        "version = 1\nname = 'dev'\nscripts = ['setup.sh']\n",
    )
    .unwrap();
    fs::write(folder.path().join("shared/setup.sh"), "echo setup").unwrap();
    let path = folder.path().join("sour.toml");
    fs::write(&path, "version = 1\nimage = 'shared/image.toml'\n").unwrap();
    let image = Config::load(&path)
        .unwrap()
        .image(&shared())
        .unwrap()
        .unwrap();
    assert_eq!(image.steps[0].script, "echo setup");
}

#[test]
fn a_missing_file_is_reported() {
    let (_folder, config) = config(
        "version = 1\npolicy = 'gone.toml'\nimage = 'gone.toml'",
        &[],
    );
    let error = config.policy(None, OFFLINE).unwrap_err().to_string();
    assert!(error.contains("gone.toml"), "{error}");
    let error = config.image(&shared()).unwrap_err().to_string();
    assert!(error.contains("gone.toml"), "{error}");
}

#[test]
fn errors_in_a_section_are_reported_in_one_line() {
    let (_folder, config) = config(
        "version = 1\n[policy]\nallow_all = true\n[image]\nname = 'a'\nflavour = 'x'\n",
        &[],
    );
    let policy = config.policy(None, OFFLINE).unwrap_err().to_string();
    assert!(policy.contains("unknown field `allow_all`"), "{policy}");
    let image = config.image(&shared()).unwrap_err().to_string();
    assert!(image.contains("unknown field `flavour`"), "{image}");
    assert!(!policy.contains('\n') && !image.contains('\n'));
}

#[test]
fn bad_config_files_are_refused() {
    let cases = [
        ("", "missing `version`"),
        ("version = 2\nfuture = true", "unsupported version 2"),
        ("version = 1\nextends = 'a/b'", "unknown field `extends`"),
        (
            "version = 1\npolicy = 3",
            "`policy` must be a path or a table",
        ),
        ("version = 1\n[policy]\nfile = 3", "`policy` has a `file`"),
        (
            "version = 1\n[image]\nversion = 1",
            "`image` cannot have its own",
        ),
        ("version = 1\n[policy", "line 2"),
    ];
    for (text, expected) in cases {
        let message = invalid(text);
        assert!(message.contains(expected), "{text:?}: {message}");
    }
}

#[test]
fn a_missing_config_names_the_path() {
    let error = Config::load(Path::new("/nonexistent/sour.toml")).unwrap_err();
    assert!(error.to_string().contains("/nonexistent/sour.toml"));
}
