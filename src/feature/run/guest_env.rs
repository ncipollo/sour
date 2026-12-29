//! The script that sets the policy's variables in the guest.

use std::collections::BTreeMap;

/// Read by the guest's shells; the golden image writes it.
const ENV_FILE: &str = "/etc/sour/env.sh";
/// Cannot be a line of the body, which all start with `export`.
const DELIMITER: &str = "SOUR_ENV";

/// Appends an `export` for each variable to the guest's environment file.
pub(super) fn script(env: &BTreeMap<String, String>) -> String {
    let exports: String = env
        .iter()
        .map(|(name, value)| format!("export {name}={}\n", quote(value)))
        .collect();
    format!(
        "set -e\n\
         [ -f {ENV_FILE} ] || {{ echo '{ENV_FILE} is missing; build the image with sour' >&2; exit 1; }}\n\
         sudo -n tee -a {ENV_FILE} >/dev/null <<'{DELIMITER}'\n\
         {exports}{DELIMITER}\n"
    )
}

/// Single quotes keep the shell from expanding anything.
fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use super::*;

    #[test]
    fn values_reach_a_shell_unchanged() {
        let values = [
            "placeholder",
            "",
            "two  words ",
            "it's \"quoted\" '' ",
            "$(touch pwned) `touch pwned` $HOME ; | & \\ \\n",
            "SOUR_ENV",
        ];
        let env: BTreeMap<String, String> = values
            .iter()
            .enumerate()
            .map(|(i, value)| (format!("V{i}"), (*value).to_owned()))
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("env.sh");
        fs::write(&file, "").unwrap();
        // Stands in for `sudo -n`.
        let sudo = dir.path().join("sudo");
        fs::write(&sudo, "#!/bin/sh\nshift\nexec \"$@\"\n").unwrap();
        fs::set_permissions(&sudo, fs::Permissions::from_mode(0o755)).unwrap();

        let script = script(&env).replace(ENV_FILE, file.to_str().unwrap());
        let print: String = env
            .keys()
            .map(|name| format!("printf '%s\\0' \"${name}\"\n"))
            .collect();
        let path = format!("{}:/usr/bin:/bin", dir.path().display());
        let output = Command::new("bash")
            .arg("-c")
            .arg(format!("{script}. {}\n{print}", file.display()))
            .env("PATH", path)
            .current_dir(dir.path())
            .output()
            .unwrap();

        assert!(output.status.success(), "{output:?}");
        let printed = String::from_utf8(output.stdout).unwrap();
        let expected: String = env.values().map(|value| format!("{value}\0")).collect();
        assert_eq!(printed, expected);
        assert!(!dir.path().join("pwned").exists());
    }

    #[test]
    fn an_image_without_the_file_is_an_error() {
        let env = BTreeMap::from([("A".to_owned(), "b".to_owned())]);
        let script = script(&env).replace(ENV_FILE, "/nonexistent/env.sh");
        let output = Command::new("bash").args(["-c", &script]).output().unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("is missing"));
    }
}
