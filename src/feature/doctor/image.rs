use crate::feature::command::CommandRunner;
use crate::feature::doctor::CheckResult;
use crate::feature::vm::tart::{self, VmInfo};

const IMAGE: &str = "golden image";
const BUILT: &str = "built image";
const VMS: &str = "running VMs";
/// Apple's license allows two running macOS VMs per Mac.
const MACOS_VM_LIMIT: usize = 2;

pub(super) fn golden_image(runner: &dyn CommandRunner, image: &str) -> CheckResult {
    let build = "run `sour image build`";
    match tart::list(runner) {
        Ok(vms) if vms.iter().any(|vm| vm.is_local() && vm.name == image) => {
            CheckResult::pass(IMAGE, image)
        }
        Ok(_) => CheckResult::fail(IMAGE, format!("{image:?} does not exist"), build),
        Err(error) => CheckResult::fail(IMAGE, error.to_string(), "fix tart first"),
    }
}

/// The image that `sour.toml` builds. Not needed to run, so a missing one only warns.
pub(super) fn built_image(runner: &dyn CommandRunner, image: &str) -> CheckResult {
    match tart::list(runner) {
        Ok(vms) if vms.iter().any(|vm| vm.is_local() && vm.name == image) => {
            CheckResult::pass(BUILT, image)
        }
        Ok(_) => CheckResult::warn(
            BUILT,
            format!("{image:?} does not exist"),
            "run `sour image build`",
        ),
        Err(error) => CheckResult::warn(BUILT, error.to_string(), "fix tart first"),
    }
}

pub(super) fn running_vms(runner: &dyn CommandRunner) -> CheckResult {
    let Ok(vms) = tart::list(runner) else {
        return CheckResult::warn(VMS, "could not be counted", "fix tart first");
    };
    let count = vms.iter().filter(|vm| is_running_macos(runner, vm)).count();
    let detail = format!("{count} macOS VMs running");
    if count < MACOS_VM_LIMIT {
        CheckResult::pass(VMS, detail)
    } else {
        CheckResult::warn(VMS, detail, "stop one; Apple allows two per Mac")
    }
}

fn is_running_macos(runner: &dyn CommandRunner, vm: &VmInfo) -> bool {
    vm.is_local() && vm.running && tart::guest_os(runner, &vm.name).is_ok_and(|os| os == "darwin")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::command::fake::FakeRunner;
    use crate::feature::doctor::Status;

    const LIST: &str = "tart list --format json";

    fn vm(name: &str, source: &str, running: bool) -> String {
        format!(r#"{{"Name":"{name}","Source":"{source}","Running":{running}}}"#)
    }

    fn listing(vms: &[String]) -> FakeRunner {
        FakeRunner::default().succeeds(LIST, &format!("[{}]", vms.join(",")))
    }

    #[test]
    fn a_missing_built_image_only_warns() {
        let status = |runner: &FakeRunner| built_image(runner, "gold").status;
        assert_eq!(
            status(&listing(&[vm("gold", "local", false)])),
            Status::Pass
        );
        assert_eq!(status(&listing(&[])), Status::Warn);
    }

    #[test]
    fn golden_image_pass_fail_and_missing_tool() {
        let status = |runner: &FakeRunner| golden_image(runner, "gold").status;
        assert_eq!(
            status(&listing(&[vm("gold", "local", false)])),
            Status::Pass
        );
        assert_eq!(status(&listing(&[vm("gold", "OCI", false)])), Status::Fail);
        assert_eq!(status(&FakeRunner::default()), Status::Fail);
    }

    #[test]
    fn warns_at_two_running_macos_vms() {
        let both = [vm("a", "local", true), vm("b", "local", true)];
        let os = |runner: FakeRunner, name: &str, os: &str| {
            let json = format!(r#"{{"OS":"{os}"}}"#);
            runner.succeeds(&format!("tart get {name} --format json"), &json)
        };
        let macos = os(os(listing(&both), "a", "darwin"), "b", "darwin");
        assert_eq!(running_vms(&macos).status, Status::Warn);
        let mixed = os(os(listing(&both), "a", "darwin"), "b", "linux");
        assert_eq!(running_vms(&mixed).status, Status::Pass);
        assert_eq!(running_vms(&FakeRunner::default()).status, Status::Warn);
    }
}
