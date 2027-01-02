use std::fs;
use std::path::PathBuf;

use super::*;
use crate::feature::command::{CommandRunner, SystemRunner};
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
        base: None,
    }
}

fn hosts(config: &Config) -> Vec<String> {
    let loaded = config.policy(None, None, OFFLINE).unwrap().unwrap();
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
    assert!(config.policy(None, None, OFFLINE).unwrap().is_none());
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
    let error = config.policy(None, None, OFFLINE).unwrap_err().to_string();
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
    let policy = config.policy(None, None, OFFLINE).unwrap_err().to_string();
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
        (
            "version = 1\nextends_secrets = true",
            "`extends_secrets` needs `extends`",
        ),
        ("version = 1\nextends = 'not a repo'", "invalid repository"),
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

/// A configuration repository with a `sour.toml`, a cache, and a config that extends the repository.
struct Remote {
    dir: tempfile::TempDir,
}

impl Remote {
    fn new(manifest: &str, files: &[(&str, &str)]) -> Self {
        let remote = Self {
            dir: tempfile::tempdir().unwrap(),
        };
        fs::create_dir(remote.origin()).unwrap();
        fs::write(remote.origin().join("sour.toml"), manifest).unwrap();
        for (name, body) in files {
            fs::write(remote.origin().join(name), body).unwrap();
        }
        let origin = remote.origin();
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
        run(&["commit", "--quiet", "--message", "change"]);
        remote
    }

    fn origin(&self) -> PathBuf {
        self.dir.path().join("origin")
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    /// A config, in the same folder, that extends the repository.
    fn config(&self, body: &str) -> Config {
        let path = self.dir.path().join("sour.toml");
        let url = format!("file://{}", self.origin().display());
        fs::write(&path, format!("version = 1\nextends = '{url}'\n{body}")).unwrap();
        Config::load(&path).unwrap()
    }

    fn checkout(&self, config: &Config) -> Checkout {
        let data = self.data();
        config
            .checkout(Some(&data), Refresh::Fetch, None)
            .unwrap()
            .unwrap()
    }

    fn policy_hosts(&self, config: &Config, base: &Checkout) -> Option<Vec<String>> {
        let data = self.data();
        let loaded = config
            .policy(Some(base), Some(&data), Refresh::Fetch)
            .unwrap()?;
        let compiled = compile(&loaded.policy).unwrap();
        Some(
            compiled
                .allow
                .iter()
                .map(|rule| rule.host.clone())
                .collect(),
        )
    }

    fn image(&self, config: &Config, base: &Checkout) -> Result<Option<Definition>, ImageError> {
        let data = self.data();
        let shared = Shared {
            data_dir: Some(&data),
            refresh: Refresh::Fetch,
            commit: None,
            base: Some(base),
        };
        config.image(&shared)
    }
}

const BOTH: &str = "version = 1\npolicy = 'policy.toml'\nimage = 'image.toml'\n";
const BASE_FILES: [(&str, &str); 3] = [
    ("policy.toml", "version = 1\n[[allow]]\nhost = 'base.com'\n"),
    (
        "image.toml",
        "version = 1\nname = 'base'\npackages = ['jq']\n",
    ),
    ("setup.sh", "echo base"),
];

#[test]
fn a_top_level_extends_applies_to_the_policy_and_the_image() {
    let remote = Remote::new(BOTH, &BASE_FILES);
    let config = remote
        .config("[policy]\n[[policy.allow]]\nhost = 'mine.com'\n[image]\npackages = ['ripgrep']\n");
    let base = remote.checkout(&config);
    assert_eq!(
        remote.policy_hosts(&config, &base).unwrap(),
        ["base.com", "mine.com"]
    );
    let image = remote.image(&config, &base).unwrap().unwrap();
    assert_eq!(image.name, "base");
    assert!(image.steps[0].script.contains("'jq' 'ripgrep'"));
    assert_eq!(image.checkout.unwrap().commit(), base.commit());
}

#[test]
fn a_config_without_sections_is_the_repositorys() {
    let remote = Remote::new(BOTH, &BASE_FILES);
    let config = remote.config("");
    let base = remote.checkout(&config);
    assert_eq!(remote.policy_hosts(&config, &base).unwrap(), ["base.com"]);
    assert_eq!(remote.image(&config, &base).unwrap().unwrap().name, "base");
}

#[test]
fn a_repository_with_one_entry_leaves_the_other_side_alone() {
    let remote = Remote::new("version = 1\npolicy = 'policy.toml'\n", &BASE_FILES);
    let config = remote.config("");
    let base = remote.checkout(&config);
    assert_eq!(remote.policy_hosts(&config, &base).unwrap(), ["base.com"]);
    assert!(remote.image(&config, &base).unwrap().is_none());
}

#[test]
fn a_section_with_its_own_extends_uses_that_repository() {
    let remote = Remote::new(BOTH, &BASE_FILES);
    let other = Remote::new(
        "version = 1\npolicy = 'p.toml'\n",
        &[("p.toml", "version = 1\n[[allow]]\nhost = 'other.com'\n")],
    );
    let url = format!("file://{}", other.origin().display());
    let config = remote.config(&format!("[policy]\nextends = '{url}'\n"));
    let base = remote.checkout(&config);
    assert_eq!(remote.policy_hosts(&config, &base).unwrap(), ["other.com"]);
    assert_eq!(remote.image(&config, &base).unwrap().unwrap().name, "base");
}

#[test]
fn the_repositorys_secrets_need_extends_secrets() {
    let inject = "[[allow]]\nhost = 'a.com'\n[[inject]]\nhost = 'a.com'\nheader = 'X-Key'\nvalue = '${{env:KEY}}'\n";
    let remote = Remote::new(
        BOTH,
        &[
            ("policy.toml", &format!("version = 1\n{inject}")),
            BASE_FILES[1],
        ],
    );
    let refused = remote.config("");
    let base = remote.checkout(&refused);
    let data = remote.data();
    let error = refused
        .policy(Some(&base), Some(&data), Refresh::Fetch)
        .unwrap_err();
    assert!(error.to_string().contains("inject"), "{error}");
    let allowed = remote.config("extends_secrets = true\n");
    let base = remote.checkout(&allowed);
    assert!(remote.policy_hosts(&allowed, &base).is_some());
}

#[test]
fn without_extends_there_is_no_checkout() {
    let (_folder, config) = config("version = 1", &[]);
    assert!(config.checkout(None, OFFLINE, None).unwrap().is_none());
}

#[test]
fn a_checkout_needs_somewhere_to_cache_the_repository() {
    let remote = Remote::new(BOTH, &BASE_FILES);
    let config = remote.config("");
    let error = config.checkout(None, Refresh::Fetch, None).unwrap_err();
    assert!(error.to_string().contains("HOME"), "{error}");
}

#[test]
fn a_file_or_a_named_config_is_used_as_given() {
    let path = |name: &str| Some(PathBuf::from(name));
    assert_eq!(
        Input::choose(path("p.toml"), None).unwrap(),
        Input::File("p.toml".into())
    );
    assert_eq!(
        Input::choose(None, path("c.toml")).unwrap(),
        Input::Config("c.toml".into())
    );
    assert_eq!(
        Config::locate(path("c.toml")).unwrap(),
        PathBuf::from("c.toml")
    );
}

#[test]
fn a_config_is_looked_for_in_the_working_directory_only_when_none_is_named() {
    // The tests run in the crate's folder, which has no `sour.toml`.
    assert!(Config::default_path().is_none());
    let error = Input::choose(None, None).unwrap_err().to_string();
    assert!(
        error.contains("no sour.toml in the working directory"),
        "{error}"
    );
}

#[test]
fn the_files_of_the_policy_are_the_config_its_file_and_its_includes() {
    let (folder, config) = config(
        "version = 1\n[policy]\nfile = 'policy.toml'\n",
        &[
            ("policy.toml", "version = 1\ninclude = ['part.toml']\n"),
            ("part.toml", "version = 1\n"),
        ],
    );
    let mut expected: Vec<PathBuf> = ["sour.toml", "policy.toml", "part.toml"]
        .iter()
        .map(|name| folder.path().join(name))
        .collect();
    let mut files = config.policy_files();
    files.sort();
    expected.sort();
    assert_eq!(files, expected);
}

#[test]
fn a_config_without_a_policy_section_has_only_itself() {
    let (folder, config) = config("version = 1\n", &[]);
    assert_eq!(config.policy_files(), [folder.path().join("sour.toml")]);
}

#[test]
fn a_run_table_names_the_image_runs_start_from() {
    let (_folder, config) = config("version = 1\n[run]\nimage = \"sour-mini\"\n", &[]);
    assert_eq!(config.run_image(), Some("sour-mini"));
}

#[test]
fn without_a_run_table_there_is_no_run_image() {
    let (_folder, config) = config("version = 1\n[image]\nname = \"other\"\n", &[]);
    assert_eq!(config.run_image(), None);
}

#[test]
fn a_bad_run_table_is_an_error() {
    let cases = [
        "run = \"sour-mini\"",
        "[run]\nimage = 3",
        "[run]\nimage = \"\"",
        "[run]\nimages = \"x\"",
    ];
    for case in cases {
        let text = format!("version = 1\n{case}\n");
        let error = Config::parse(&text, Path::new("sour.toml")).unwrap_err();
        assert!(error.to_string().contains("`run`"), "{case}: {error}");
    }
}

#[test]
fn the_image_section_can_declare_the_name_it_builds() {
    let (_inline, named) = config("version = 1\n[image]\nname = \"dev\"\n", &[]);
    assert_eq!(named.declared_image_name(), Some("dev"));
    let (_file, from_file) = config("version = 1\nimage = \"image.toml\"\n", &[]);
    assert_eq!(from_file.declared_image_name(), None);
}
