//! Runs the build script against stand-ins for `tart` and `df`.

use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use crate::feature::image::SCRIPT;

fn stub(directory: &Path, name: &str, body: &str) {
    let path = directory.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A host with `free_gb` free, the given local VMs and, optionally, the upstream image cached.
/// The build stops at the first step after the checks, which asks `sour` for the CA.
fn run(args: &[&str], free_gb: u64, local: &str, cached: &str) -> Output {
    let dir = tempfile::tempdir().unwrap();
    let tart = format!(
        r#"case "$*" in
*"--source local"*) echo "{local}" ;;
*"--source oci"*) echo "{cached}" ;;
*) echo "unexpected tart $*" >&2; exit 1 ;;
esac"#
    );
    stub(dir.path(), "tart", &tart);
    let kilobytes = free_gb * 1024 * 1024;
    let df = format!("echo header; echo disk 0 0 {kilobytes} 0% /");
    stub(dir.path(), "df", &df);
    let sour = r#"[ "$1" != storage ] || exit 0
echo reached-ensure-ca >&2
exit 1"#;
    stub(dir.path(), "sour", sour);
    let path = env::var("PATH").unwrap();
    Command::new("bash")
        .args(["-c", SCRIPT, "build-image.sh"])
        .args(args)
        .env("PATH", format!("{}:{path}", dir.path().display()))
        .env("SOUR_BIN", dir.path().join("sour"))
        .env("HOME", dir.path())
        .env_remove("TART_HOME")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    [&output.stdout[..], &output.stderr[..]]
        .map(String::from_utf8_lossy)
        .concat()
}

#[test]
fn rejects_bad_arguments() {
    for args in [
        &["--flavor", "huge"][..],
        &["--flavor"],
        &["--os", "ventura"],
        &["--os"],
        &["--name", "-x"],
        &["--name", "sour-run-1-0123abcd"],
        &["--name", "ghcr.io/org/image"],
        &["--push"],
    ] {
        let output = run(args, 500, "", "");
        assert_eq!(output.status.code(), Some(2), "{args:?}: {}", text(&output));
    }
    assert!(run(&["--help"], 0, "", "").status.success());
}

#[test]
fn says_the_download_size_before_starting() {
    for (flavor, size) in [("base", "34 GB"), ("xcode", "70 GB")] {
        let output = run(&["--flavor", flavor], 500, "", "");
        let text = text(&output);
        assert!(text.contains(&format!("about {size}")), "{text}");
        assert!(text.contains("reached-ensure-ca"), "{text}");
    }
}

#[test]
fn stops_when_the_disk_is_too_full() {
    for (flavor, needed) in [("base", 50), ("xcode", 100)] {
        let output = run(&["--flavor", flavor], needed - 1, "", "");
        let text = text(&output);
        let expected = format!("{needed} GB needed, {} GB free", needed - 1);
        assert!(text.contains(&expected), "{text}");
        assert!(!text.contains("reached-ensure-ca"), "{text}");
    }
}

#[test]
fn a_cached_download_needs_less_space() {
    let cached = "ghcr.io/cirruslabs/macos-golden-gate-base:latest";
    let text = text(&run(&[], 10, "", cached));
    assert!(text.contains("already downloaded"), "{text}");
    assert!(text.contains("reached-ensure-ca"), "{text}");
}

#[test]
fn replacing_an_image_needs_confirmation() {
    let refused = text(&run(&[], 500, "sour-golden-base", ""));
    assert!(
        refused.contains("left sour-golden-base unchanged"),
        "{refused}"
    );
    let accepted = text(&run(&["--yes"], 500, "sour-golden-base", ""));
    assert!(accepted.contains("reached-ensure-ca"), "{accepted}");
}

const VERSIONS: [(&str, &str, &str, u64); 8] = [
    ("sonoma", "base", "22 GB", 60),
    ("sequoia", "base", "25 GB", 60),
    ("tahoe", "base", "27 GB", 60),
    ("golden-gate", "base", "34 GB", 50),
    ("sonoma", "xcode", "63 GB", 150),
    ("sequoia", "xcode", "68 GB", 150),
    ("tahoe", "xcode", "70 GB", 150),
    ("golden-gate", "xcode", "70 GB", 100),
];

#[test]
fn each_version_has_its_own_upstream_image_and_sizes() {
    for (os, flavor, size, needed) in VERSIONS {
        let args = ["--os", os, "--flavor", flavor];
        let started = text(&run(&args, needed, "", ""));
        let upstream = format!("about {size}: ghcr.io/cirruslabs/macos-{os}-{flavor}:latest");
        assert!(started.contains(&upstream), "{started}");
        assert!(started.contains("reached-ensure-ca"), "{started}");

        let full = text(&run(&args, needed - 1, "", ""));
        assert!(full.contains(&format!("{needed} GB needed")), "{full}");
    }
}

#[test]
fn only_golden_gate_leaves_the_version_out_of_the_name() {
    for (os, flavor, _, _) in VERSIONS {
        let name = if os == "golden-gate" {
            format!("sour-golden-{flavor}")
        } else {
            format!("sour-golden-{os}-{flavor}")
        };
        let output = text(&run(&["--os", os, "--flavor", flavor], 500, &name, ""));
        let expected = format!("left {name} unchanged");
        assert!(output.contains(&expected), "{output}");
    }
}

#[test]
fn a_cached_download_of_another_version_does_not_count() {
    let cached = "ghcr.io/cirruslabs/macos-golden-gate-base:latest";
    let text = text(&run(&["--os", "tahoe"], 10, "", cached));
    assert!(!text.contains("already downloaded"), "{text}");
    assert!(text.contains("60 GB needed"), "{text}");
}
