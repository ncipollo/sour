use crate::feature::command::{CommandError, CommandRunner};
use crate::feature::doctor::CheckResult;
use crate::feature::vm::tart::TART;

type Version = (u32, u32, u32);

struct Tool {
    program: &'static str,
    minimum: Version,
    install_hint: &'static str,
}

pub(super) fn tart(runner: &dyn CommandRunner) -> CheckResult {
    // 2.41.0 is the first release with `--net-fd`; see docs/lockdown.md.
    check(
        runner,
        &Tool {
            program: TART,
            minimum: (2, 41, 0),
            install_hint: "see https://github.com/openai/tart",
        },
    )
}

pub(super) fn mitmdump(runner: &dyn CommandRunner) -> CheckResult {
    check(
        runner,
        &Tool {
            program: "mitmdump",
            minimum: (12, 0, 0),
            install_hint: "see https://docs.mitmproxy.org/stable/overview/installation/",
        },
    )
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
    let name = tool.program;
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
        let with =
            |output| mitmdump(&FakeRunner::default().succeeds("mitmdump --version", output)).status;
        let banner = "Mitmproxy: 12.3.2 binary\nPython:    3.15.2\n";
        assert_eq!(with(banner), Status::Pass);
        assert_eq!(with("Mitmproxy: 11.1.0\nPython: 13.0.0\n"), Status::Fail);
        assert_eq!(mitmdump(&FakeRunner::default()).status, Status::Fail);
        let broken = FakeRunner::default().fails("mitmdump --version", "boom");
        assert!(mitmdump(&broken).detail.contains("boom"));
    }
}
