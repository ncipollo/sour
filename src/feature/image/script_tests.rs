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
    stub(dir.path(), "sour", "echo reached-ensure-ca >&2; exit 1");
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
