//! The script that sets the policy's variables in the guest.

use std::collections::BTreeMap;

/// Read by the guest's shells; the golden image writes it.
const ENV_FILE: &str = "/etc/sour/env.sh";
/// Cannot be a line of the body, which all start with `export`.
const DELIMITER: &str = "SOUR_ENV";
const MEMORY_DIR: &str = "/private/var/run/sour";
/// Named in full: `sudo`'s search path does not have it.
const MOUNT_TMPFS: &str = "/sbin/mount_tmpfs";

/// Sets an `export` for each variable in the guest's shells. A VM that will be saved gets them in
/// memory, so that they are not part of the image.
pub(super) fn script(env: &BTreeMap<String, String>, in_memory: bool) -> String {
    let exports: String = env
        .iter()
        .map(|(name, value)| format!("export {name}={}\n", quote(value)))
        .collect();
    let check = format!(
        "set -e\n\
         [ -f {ENV_FILE} ] || {{ echo '{ENV_FILE} is missing; build the image with sour' >&2; exit 1; }}\n"
    );
    let write = if in_memory {
        write_to_memory(&exports)
    } else {
        format!("sudo -n tee -a {ENV_FILE} >/dev/null <<'{DELIMITER}'\n{exports}{DELIMITER}\n")
    };
    check + &write
}

/// Writes the variables to a file on a `tmpfs`, and has the environment file read it if it is
/// there. That line stays in a saved image, and does nothing in a later run without variables.
fn write_to_memory(exports: &str) -> String {
    let file = format!("{MEMORY_DIR}/env.sh");
    let source = format!("[ ! -r {file} ] || . {file}");
    format!(
        "sudo -n mkdir -p {MEMORY_DIR}\n\
         sudo -n {MOUNT_TMPFS} -s 1m {MEMORY_DIR}\n\
         sudo -n chmod 755 {MEMORY_DIR}\n\
         sudo -n tee {file} >/dev/null <<'{DELIMITER}'\n\
         {exports}{DELIMITER}\n\
         sudo -n chmod 644 {file}\n\
         grep -qxF '{source}' {ENV_FILE} || echo '{source}' | sudo -n tee -a {ENV_FILE} >/dev/null\n"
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
        for in_memory in [false, true] {
            check_values(in_memory);
        }
    }

    fn check_values(in_memory: bool) {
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

        // Stands in for the `tmpfs`, which only the guest can mount.
        let memory = dir.path().join("memory");
        let script = script(&env, in_memory)
            .replace(ENV_FILE, file.to_str().unwrap())
            .replace(MEMORY_DIR, memory.to_str().unwrap())
            .replace(MOUNT_TMPFS, "true");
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
        let kept = fs::read_to_string(&file).unwrap();
        assert_eq!(kept.contains("placeholder"), !in_memory, "{kept}");
        if in_memory {
            // What a later run of a saved image sees.
            fs::remove_dir_all(&memory).unwrap();
            let later = format!("set -e; . {}; echo ok", file.display());
            let output = Command::new("bash").args(["-c", &later]).output().unwrap();
            assert_eq!(output.stdout, b"ok\n", "{output:?}");
        }
    }

    #[test]
    fn an_image_without_the_file_is_an_error() {
        let env = BTreeMap::from([("A".to_owned(), "b".to_owned())]);
        let script = script(&env, false).replace(ENV_FILE, "/nonexistent/env.sh");
        let output = Command::new("bash").args(["-c", &script]).output().unwrap();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("is missing"));
    }
}
