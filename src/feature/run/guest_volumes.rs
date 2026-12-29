//! The script that waits for the guest to mount the run's volumes and lets its user write to them.
//!
//! A new volume belongs to root, so ownership is turned off on each: the guest's user then owns
//! everything on it, in this run and later ones.

use crate::feature::volume::VolumeMount;

const VOLUMES: &str = "/Volumes";
/// Half-second looks at each volume, well within the time a guest script gets.
const ATTEMPTS: u32 = 40;

pub(super) fn script(volumes: &[VolumeMount]) -> String {
    wait_under(VOLUMES, ATTEMPTS, volumes)
}

/// A volume's name has nothing a shell would interpret.
fn wait_under(root: &str, attempts: u32, volumes: &[VolumeMount]) -> String {
    let names: Vec<&str> = volumes.iter().map(|volume| volume.name.as_str()).collect();
    format!(
        "for name in {}; do\n\
         tries=0\n\
         until [ -d \"{root}/$name\" ]; do\n\
         tries=$((tries + 1))\n\
         [ \"$tries\" -lt {attempts} ] || {{ echo \"{root}/$name did not mount\" >&2; exit 1; }}\n\
         sleep 0.5\n\
         done\n\
         sudo -n /usr/sbin/diskutil disableOwnership \"{root}/$name\" >/dev/null || exit 1\n\
         done\n",
        names.join(" ")
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use super::*;

    #[test]
    fn waits_for_every_volume_then_turns_ownership_off() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        let volumes: Vec<VolumeMount> = ["cache", "repos:ro"]
            .iter()
            .map(|value| value.parse().unwrap())
            .collect();
        // Stands in for `sudo`, and records what it was asked to run.
        let sudo = dir.path().join("sudo");
        let calls = dir.path().join("calls");
        // Not `echo`, which in some shells takes a leading `-n` as its own.
        let record = format!("#!/bin/sh\nprintf '%s\\n' \"$*\" >>'{}'\n", calls.display());
        fs::write(&sudo, record).unwrap();
        fs::set_permissions(&sudo, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{root}:/usr/bin:/bin");
        let run = || {
            let script = wait_under(root, 2, &volumes);
            let mut bash = Command::new("bash");
            bash.args(["-c", &script]).env("PATH", &path);
            bash.output().unwrap()
        };
        fs::create_dir(dir.path().join("cache")).unwrap();
        let output = run();
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("repos did not mount"));
        fs::create_dir(dir.path().join("repos")).unwrap();
        fs::remove_file(&calls).unwrap();
        assert!(run().status.success());
        let expected: String = ["cache", "repos"]
            .map(|name| format!("-n /usr/sbin/diskutil disableOwnership {root}/{name}\n"))
            .concat();
        assert_eq!(fs::read_to_string(&calls).unwrap(), expected);
    }
}
