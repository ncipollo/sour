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
    outdated: bool,
    update_fails: bool,
}

const CURRENT: Host = Host {
    brew: true,
    from_brew: true,
    on_path: true,
    outdated: false,
    update_fails: false,
};

const BARE: Host = Host {
    from_brew: false,
    on_path: false,
    ..CURRENT
};

struct Run {
    success: bool,
    output: String,
    /// The `brew` commands that change something.
    changes: Vec<String>,
}

fn stub(directory: &Path, name: &str, body: &str) {
    let path = directory.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// The stubs are all the script can see, apart from the two filters it uses.
fn stubs(directory: &Path, host: Host) {
    for tool in ["grep", "head"] {
        let real = ["/usr/bin", "/bin"]
            .map(|bin| Path::new(bin).join(tool))
            .into_iter()
            .find(|path| path.exists())
            .unwrap();
        symlink(real, directory.join(tool)).unwrap();
    }
    if host.on_path {
        stub(directory, "tart", "exit 0");
        stub(directory, "mitmdump", "exit 0");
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
    stubs(dir.path(), host);
    let changes = dir.path().join("changes");
    let output = Command::new("/bin/bash")
        .args(["-c", SCRIPT, "setup.sh"])
        .env("PATH", dir.path())
        .env("CHANGES", &changes)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let changes = fs::read_to_string(changes).unwrap_or_default();
    Run {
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
        ["install openai/tools/tart", "install --cask mitmproxy"]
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
            "upgrade --cask mitmproxy"
        ]
    );
}

#[test]
fn skips_what_is_current() {
    let run = run(CURRENT);
    assert!(run.success, "{}", run.output);
    assert!(run.changes.is_empty(), "{:?}", run.changes);
    assert!(run.output.contains("openai/tools/tart is up to date"));
    assert!(run.output.contains("mitmproxy is up to date"));
}

#[test]
fn leaves_other_installations_alone() {
    let run = run(Host {
        from_brew: false,
        ..CURRENT
    });
    assert!(run.success, "{}", run.output);
    assert!(run.changes.is_empty(), "{:?}", run.changes);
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
        missing.output.contains("tart mitmdump"),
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
    assert_eq!(run.changes.len(), 2);
}
