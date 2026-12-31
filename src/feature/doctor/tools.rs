use std::env;
use std::fs::{self, DirBuilder};
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::process;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::feature::command::{CommandError, CommandRunner};
use crate::feature::doctor::{CheckResult, Status};
use crate::feature::proxy::mitmdump;
use crate::feature::vm::tart::TART;

/// Imports what `sour_policy.py` imports; see its docstring.
/// Tells the probes of one process apart, which `sour run` tests make in parallel.
static PROBES: AtomicUsize = AtomicUsize::new(0);

const PROBE: &str = include_str!("../../../addon/probe.py");

type Version = (u32, u32, u32);

struct Tool<'a> {
    name: &'static str,
    program: &'a str,
    minimum: Version,
    install_hint: &'static str,
}

pub(super) fn tart(runner: &dyn CommandRunner) -> CheckResult {
    // 2.41.0 is the first release with `--net-fd`; see docs/lockdown.md.
    check(
        runner,
        &Tool {
            name: TART,
            program: TART,
            minimum: (2, 41, 0),
            install_hint: "see https://github.com/openai/tart",
        },
    )
}

pub(super) fn mitmdump(runner: &dyn CommandRunner, data_dir: Option<&Path>) -> CheckResult {
    let program = mitmdump::program(data_dir);
    let program = program.to_string_lossy();
    let found = check(
        runner,
        &Tool {
            name: "mitmdump",
            program: &program,
            minimum: (12, 0, 0),
            install_hint: "run `sour setup`, or see https://docs.mitmproxy.org/stable/overview/installation/",
        },
    );
    if found.status == Status::Pass {
        probe(runner, &program).unwrap_or(found)
    } else {
        found
    }
}

/// Some builds of mitmproxy, such as the Homebrew cask, bundle a Python without modules that the
/// addon imports. They report a version and proxy, but the addon cannot load. `Some` is a failure.
fn probe(runner: &dyn CommandRunner, program: &str) -> Option<CheckResult> {
    let fail = |detail: String| {
        CheckResult::fail(
            "mitmdump",
            format!("cannot load the policy addon: {detail}"),
            "run `sour setup`, which installs a mitmproxy that can",
        )
    };
    let dir = env::temp_dir().join(format!(
        "sour-doctor-{}-{}",
        process::id(),
        PROBES.fetch_add(1, Ordering::Relaxed)
    ));
    let script = dir.join("probe.py");
    let config = dir.join("confdir");
    let prepared = DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .and_then(|()| fs::write(&script, PROBE));
    if let Err(error) = prepared {
        return Some(fail(format!("cannot write {}: {error}", script.display())));
    }
    let output = runner.run(
        program,
        &[
            "-n",
            "--set",
            &format!("confdir={}", config.display()),
            "-s",
            &script.to_string_lossy(),
        ],
    );
    let _ = fs::remove_dir_all(&dir);
    match output {
        Ok(output) if output.success => None,
        Ok(output) => Some(fail(last_line(&output.stderr, &output.stdout))),
        Err(error) => Some(fail(error.to_string())),
    }
}

/// The line of the output that names the error, such as `ModuleNotFoundError: ...`, or else its
/// last line. mitmdump ends with a line that only says that an error was logged.
fn last_line(stderr: &str, stdout: &str) -> String {
    let lines = || [stderr, stdout].into_iter().flat_map(str::lines);
    let named = lines().rfind(|line| line.contains("Error:"));
    let last = lines().rfind(|line| !line.trim().is_empty());
    named
        .or(last)
        .unwrap_or("no error output")
        .trim()
        .to_owned()
}

/// Only policies and image definitions that `extends` a repository need `git`.
pub(super) fn git(runner: &dyn CommandRunner) -> CheckResult {
    let version = |program| runner.stdout(program, &["--version"]).ok();
    let Some(output) = version("git") else {
        return CheckResult::warn(
            "git",
            "not available",
            "needed only to `extends` a repository",
        );
    };
    let found = output.lines().next().unwrap_or_default();
    let found = found.trim_start_matches("git version ");
    let gh = if version("gh").is_some() {
        ", with gh"
    } else {
        ""
    };
    CheckResult::pass("git", format!("{found}{gh}"))
}

fn check(runner: &dyn CommandRunner, tool: &Tool) -> CheckResult {
    let name = tool.name;
    let output = match runner.stdout(tool.program, &["--version"]) {
        Ok(output) => output,
        Err(CommandError::NotFound(_)) => {
            return CheckResult::fail(name, "not found on PATH", tool.install_hint);
        }
        Err(error) => return CheckResult::fail(name, error.to_string(), tool.install_hint),
    };
    let (major, minor, patch) = tool.minimum;
    let needed = format!("install {major}.{minor}.{patch} or later");
    match parse_version(&output) {
        Some(found @ (a, b, c)) if found >= tool.minimum => {
            CheckResult::pass(name, format!("{a}.{b}.{c}"))
        }
        Some((a, b, c)) => CheckResult::fail(name, format!("{a}.{b}.{c} is too old"), needed),
        None => CheckResult::fail(name, "cannot read its version", needed),
    }
}

/// The first `x.y.z` in the output. Later ones belong to Python and OpenSSL.
fn parse_version(output: &str) -> Option<Version> {
    output.split_whitespace().find_map(|word| {
        let mut parts = word.split('.').map(|part| part.parse().ok());
        Some((parts.next()??, parts.next()??, parts.next()??))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::command::fake::FakeRunner;
    use crate::feature::doctor::Status;

    fn tart_with(version: &str) -> CheckResult {
        tart(&FakeRunner::default().succeeds("tart --version", version))
    }

    #[test]
    fn tart_pass_fail_and_missing() {
        assert_eq!(tart_with("2.41.0\n").status, Status::Pass);
        assert_eq!(tart_with("2.40.9\n").status, Status::Fail);
        assert_eq!(tart_with("dev\n").status, Status::Fail);
        let missing = tart(&FakeRunner::default());
        assert_eq!(missing.status, Status::Fail);
        assert!(missing.to_string().contains("github.com/openai/tart"));
    }

    #[test]
    fn mitmdump_pass_fail_and_missing() {
        let with = |output| {
            let runner = FakeRunner::default()
                .succeeds("mitmdump --version", output)
                .succeeds("mitmdump -n *", "");
            mitmdump(&runner, None).status
        };
        let banner = "Mitmproxy: 12.3.2 binary\nPython:    3.15.2\n";
        assert_eq!(with(banner), Status::Pass);
        assert_eq!(with("Mitmproxy: 11.1.0\nPython: 13.0.0\n"), Status::Fail);
        assert_eq!(mitmdump(&FakeRunner::default(), None).status, Status::Fail);
        let broken = FakeRunner::default().fails("mitmdump --version", "boom");
        assert!(mitmdump(&broken, None).detail.contains("boom"));
    }

    #[test]
    fn mitmdump_that_cannot_load_the_addon_fails() {
        let runner = FakeRunner::default()
            .succeeds("mitmdump --version", "Mitmproxy: 12.3.2 binary\n")
            .fails(
                "mitmdump -n *",
                "Traceback\nModuleNotFoundError: Standard library module 'sqlite3' was not found\n",
            );
        let result = mitmdump(&runner, None);
        assert_eq!(result.status, Status::Fail);
        let message = result.to_string();
        assert!(message.contains("sqlite3"), "{message}");
        assert!(message.contains("sour setup"), "{message}");
    }
}
