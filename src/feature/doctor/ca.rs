use std::path::Path;

use crate::feature::data_dir::proxy_config_dir;
use crate::feature::doctor::CheckResult;

const NAME: &str = "proxy CA";
const CA_CERTIFICATE: &str = "mitmproxy-ca-cert.pem";

pub(super) fn check(data_dir: Option<&Path>) -> CheckResult {
    let Some(data_dir) = data_dir else {
        return CheckResult::fail(NAME, "no home directory", "set HOME");
    };
    if proxy_config_dir(data_dir).join(CA_CERTIFICATE).is_file() {
        CheckResult::pass(NAME, "present")
    } else {
        CheckResult::pass(NAME, "not created yet; it is generated on first use")
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::feature::doctor::Status;

    #[test]
    fn a_missing_ca_is_not_a_failure() {
        let dir = tempfile::tempdir().unwrap();
        let missing = check(Some(dir.path()));
        assert_eq!(missing.status, Status::Pass);
        assert!(missing.detail.contains("first use"));

        let config = proxy_config_dir(dir.path());
        fs::create_dir_all(&config).unwrap();
        fs::write(config.join(CA_CERTIFICATE), "").unwrap();
        assert_eq!(check(Some(dir.path())).detail, "present");
    }

    #[test]
    fn needs_a_home_directory() {
        assert_eq!(check(None).status, Status::Fail);
    }
}
