use std::env::consts;

use crate::feature::doctor::CheckResult;

const NAME: &str = "host";

/// The operating system and architecture `sour` is running on.
#[derive(Debug, Clone)]
pub struct Platform {
    os: String,
    arch: String,
}

impl Platform {
    pub fn new(os: &str, arch: &str) -> Self {
        Self {
            os: os.to_owned(),
            arch: arch.to_owned(),
        }
    }

    pub fn current() -> Self {
        Self::new(consts::OS, consts::ARCH)
    }
}

pub(super) fn check(platform: &Platform) -> CheckResult {
    let found = format!("{} on {}", platform.os, platform.arch);
    if platform.os == "macos" && platform.arch == "aarch64" {
        CheckResult::pass(NAME, "macOS on Apple silicon")
    } else {
        CheckResult::fail(NAME, found, "sour needs macOS on Apple silicon")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::doctor::Status;

    #[test]
    fn requires_macos_on_apple_silicon() {
        let status = |os, arch| check(&Platform::new(os, arch)).status;
        assert_eq!(status("macos", "aarch64"), Status::Pass);
        assert_eq!(status("macos", "x86_64"), Status::Fail);
        assert_eq!(status("linux", "aarch64"), Status::Fail);
    }
}
