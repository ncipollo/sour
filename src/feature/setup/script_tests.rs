//! Runs the setup script against stand-ins for `brew`, `tart` and `mitmdump`.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::feature::setup::SCRIPT;

/// The Mac the script finds.
#[derive(Clone, Copy)]
struct Host {
    brew: bool,
    /// Whether Homebrew installed the tools.
    from_brew: bool,
    on_path: bool,
    /// Whether the virtual environment for mitmproxy exists.
    venv: bool,
    /// Whether there is a `python3` with sqlite3.
    python: bool,
    outdated: bool,
    update_fails: bool,
    /// Whether `~/.sour` was left readable by others.
    open_sour: bool,
}

const CURRENT: Host = Host {
    brew: true,
    from_brew: true,
    on_path: true,
    venv: true,
    python: true,
    outdated: false,
    update_fails: false,
    open_sour: false,
};

const BARE: Host = Host {
    from_brew: false,
    on_path: false,
    venv: false,
    ..CURRENT
};

struct Run {
    success: bool,
    output: String,
    /// The `brew` commands that change something.
    changes: Vec<String>,
    /// The permission bits of `~/.sour` afterwards, if it exists.
    sour_mode: Option<u32>,
}

fn stub(directory: &Path, name: &str, body: &str) {
    let path = directory.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// What the virtual environment's `python` does: records the `-m` commands.
const VENV_PYTHON: &str = r#"[ "$1" = -m ] && echo "venv-python $*" >>"$CHANGES"
exit 0"#;

fn venv_python(home: &Path) {
    let bin = home.join(".sour/mitmproxy-venv/bin");
    fs::create_dir_all(&bin).unwrap();
    stub(&bin, "python", VENV_PYTHON);
}

fn open_sour(home: &Path) {
    fs::set_permissions(home.join(".sour"), fs::Permissions::from_mode(0o755)).unwrap();
}

/// The stubs are all the script can see, apart from the two filters it uses.
fn stubs(directory: &Path, home: &Path, host: Host) {
    for tool in ["grep", "head", "mkdir", "chmod"] {
        let real = ["/usr/bin", "/bin"]
            .map(|bin| Path::new(bin).join(tool))
            .into_iter()
            .find(|path| path.exists())
            .unwrap();
        symlink(real, directory.join(tool)).unwrap();
    }
    if host.on_path {
        stub(directory, "tart", "exit 0");
    }
    if host.venv {
        venv_python(home);
    }
    if host.open_sour {
        fs::create_dir_all(home.join(".sour")).unwrap();
        open_sour(home);
    }
    if host.python {
        // `python3 -c ...` checks for modules; `python3 -m venv --clear DIR` makes the environment.
        let python = format!(
            r#"[ "$1" = -m ] && {{ echo "create venv" >>"$CHANGES"; mkdir -p "$4/bin"
printf '#!/bin/sh\n%s\n' '{}' >"$4/bin/python"; chmod +x "$4/bin/python"; }}
exit 0"#,
            VENV_PYTHON.replace('\n', "; ")
        );
        stub(directory, "python3", &python);
    }
    if host.brew {
        let (formulae, casks) = if host.from_brew {
            ("openai/tools/tart", "mitmproxy")
        } else {
            ("openai/tools/softnet", "other")
        };
        let outdated = if host.outdated {
            r#"echo "$4"; exit 1"#
        } else {
            "exit 0"
        };
        let update = i32::from(host.update_fails);
        let brew = format!(
            r#"case "$1 $2" in
"list --formula") echo "{formulae}" ;;
"list --cask") echo "{casks}" ;;
"outdated "*) {outdated} ;;
"update "*) exit {update} ;;
*) echo "$*" >>"$CHANGES" ;;
esac"#
        );
        stub(directory, "brew", &brew);
    }
}

fn run(host: Host) -> Run {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    stubs(dir.path(), &home, host);
    let changes = dir.path().join("changes");
    let output = Command::new("/bin/bash")
        .args(["-c", &format!("umask 022\n{SCRIPT}"), "setup.sh"])
        .env("PATH", dir.path())
        .env("CHANGES", &changes)
        .env("HOME", &home)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let changes = fs::read_to_string(changes).unwrap_or_default();
    let sour_mode = fs::metadata(home.join(".sour"))
        .ok()
        .map(|meta| meta.permissions().mode() & 0o777);
    Run {
        sour_mode,
        success: output.status.success(),
        output: [&output.stdout[..], &output.stderr[..]]
            .map(String::from_utf8_lossy)
            .concat(),
        changes: changes.lines().map(str::to_owned).collect(),
    }
}

#[test]
fn installs_what_is_missing() {
    let run = run(BARE);
    assert!(run.success, "{}", run.output);
    assert_eq!(
        run.changes,
        [
            "install openai/tools/tart",
            "create venv",
            "venv-python -m pip install --quiet --upgrade mitmproxy"
        ]
    );
}

#[test]
fn upgrades_what_is_outdated() {
    let run = run(Host {
        outdated: true,
        ..CURRENT
    });
    assert!(run.success, "{}", run.output);
    assert_eq!(
        run.changes,
        [
            "upgrade --formula openai/tools/tart",
            "venv-python -m pip install --quiet --upgrade mitmproxy"
        ]
    );
}

#[test]
fn skips_what_is_current() {
    let run = run(CURRENT);
    assert!(run.success, "{}", run.output);
    assert_eq!(
        run.changes,
        ["venv-python -m pip install --quiet --upgrade mitmproxy"]
    );
    assert!(run.output.contains("openai/tools/tart is up to date"));
    assert!(run.output.contains("does not use it"), "{}", run.output);
}

#[test]
fn leaves_other_installations_alone() {
    let run = run(Host {
        from_brew: false,
        ..CURRENT
    });
    assert!(run.success, "{}", run.output);
    assert_eq!(
        run.changes,
        ["venv-python -m pip install --quiet --upgrade mitmproxy"]
    );
    assert!(run.output.contains("leaving it alone"), "{}", run.output);
}

#[test]
fn needs_homebrew_only_to_install() {
    let missing = run(Host {
        brew: false,
        ..BARE
    });
    assert!(!missing.success);
    assert!(
        missing.output.contains("https://brew.sh"),
        "{}",
        missing.output
    );
    assert!(
        missing.output.contains("install: tart"),
        "{}",
        missing.output
    );

    let present = run(Host {
        brew: false,
        ..CURRENT
    });
    assert!(present.success, "{}", present.output);
}

#[test]
fn carries_on_when_homebrew_cannot_update() {
    let run = run(Host {
        update_fails: true,
        ..BARE
    });
    assert!(run.success, "{}", run.output);
    assert!(
        run.output.contains("cannot update Homebrew"),
        "{}",
        run.output
    );
    assert_eq!(run.changes.len(), 3);
}

#[test]
fn makes_the_environment_again_when_its_python_is_gone() {
    let run = run(Host {
        venv: false,
        ..CURRENT
    });
    assert!(run.success, "{}", run.output);
    assert_eq!(
        run.changes,
        [
            "create venv",
            "venv-python -m pip install --quiet --upgrade mitmproxy"
        ]
    );
}

#[test]
fn says_what_to_do_without_a_python_that_has_sqlite3() {
    let run = run(Host {
        venv: false,
        python: false,
        ..CURRENT
    });
    assert!(!run.success);
    assert!(run.output.contains("xcode-select"), "{}", run.output);
    assert!(run.changes.is_empty(), "{:?}", run.changes);
}

#[test]
fn makes_a_new_sour_directory_private() {
    let run = run(BARE);
    assert!(run.success, "{}", run.output);
    assert_eq!(run.sour_mode, Some(0o700));
}

#[test]
fn makes_an_open_sour_directory_private() {
    let run = run(Host {
        venv: true,
        open_sour: true,
        ..CURRENT
    });
    assert!(run.success, "{}", run.output);
    assert_eq!(run.sour_mode, Some(0o700));
}
