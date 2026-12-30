use std::io;

use crate::feature::command::CommandRunner;
use crate::feature::vm::tart::{self, TART, TartError, VmInfo};
use crate::feature::vm::{ThrowawayName, VmName};

/// Clones, stops and removes VMs.
pub struct Vms<'a> {
    runner: &'a dyn CommandRunner,
}

impl<'a> Vms<'a> {
    pub fn new(runner: &'a dyn CommandRunner) -> Self {
        Self { runner }
    }

    pub fn clone_vm(&self, source: &VmName, target: &VmName) -> Result<(), TartError> {
        self.tart(&["clone", source.as_str(), target.as_str()])
    }

    /// Stops a VM. Succeeds if it is already stopped or gone.
    pub fn stop(&self, name: &VmName) -> Result<(), TartError> {
        self.tart(&["stop", name.as_str()])
            .or_else(|error| self.tolerate(error, name, |vm| !vm.running))
    }

    /// Deletes a throwaway VM. Succeeds if it is already gone.
    pub fn delete(&self, vm: &ThrowawayName) -> Result<(), TartError> {
        let name = vm.name();
        self.tart(&["delete", name.as_str()])
            .or_else(|error| self.tolerate(error, name, |_| false))
    }

    /// Stops and deletes a throwaway VM.
    pub fn remove(&self, vm: &ThrowawayName) -> Result<(), TartError> {
        // A failed stop must not prevent the delete; report it only if the VM survives.
        let stopped = self.stop(vm.name());
        self.delete(vm).or_else(|error| stopped.and(Err(error)))
    }

    /// Whether there is a local VM or image of this name.
    pub fn exists(&self, name: &VmName) -> Result<bool, TartError> {
        Ok(tart::list(self.runner)?
            .iter()
            .any(|vm| vm.is_local() && vm.name == name.as_str()))
    }

    /// Gives a stopped throwaway VM the name of an image, replacing the image of that name. The old
    /// one is set aside until then, so that a failure leaves it as it was. Returns its name if it
    /// could not be deleted afterwards.
    pub fn promote(&self, vm: &ThrowawayName, image: &VmName) -> Result<Option<VmName>, TartError> {
        if !self.exists(image)? {
            self.rename(vm.name(), image)?;
            return Ok(None);
        }
        let aside = VmName(format!("{}-replaced", image.as_str()));
        self.rename(image, &aside)?;
        if let Err(error) = self.rename(vm.name(), image) {
            // The first failure is the one to report.
            let _ = self.rename(&aside, image);
            return Err(error);
        }
        let deleted = self.tart(&["delete", aside.as_str()]);
        Ok(deleted.is_err().then_some(aside))
    }

    fn rename(&self, from: &VmName, to: &VmName) -> Result<(), TartError> {
        self.tart(&["rename", from.as_str(), to.as_str()])
    }

    /// The guest's address, asked of the guest agent: `tart`'s other ways of finding it read the
    /// host's networking, which a `--net-fd` VM is not part of.
    pub fn ip(&self, name: &VmName) -> Result<String, TartError> {
        let args = ["ip", "--resolver", "agent", name.as_str()];
        let output = self.runner.stdout(TART, &args)?;
        Ok(output.trim().to_owned())
    }

    /// Throwaway VMs whose `sour` process is gone, left over from crashed runs.
    pub fn leftovers(&self) -> Result<Vec<ThrowawayName>, TartError> {
        self.leftovers_where(is_process_alive)
    }

    fn leftovers_where(
        &self,
        is_alive: impl Fn(u32) -> bool,
    ) -> Result<Vec<ThrowawayName>, TartError> {
        Ok(tart::list(self.runner)?
            .iter()
            .filter(|vm| vm.is_local())
            .filter_map(|vm| ThrowawayName::parse(&vm.name))
            .filter(|vm| !is_alive(vm.owner()))
            .collect())
    }

    fn tart(&self, args: &[&str]) -> Result<(), TartError> {
        self.runner.stdout(TART, args)?;
        Ok(())
    }

    /// Forgives a failed command if the VM is gone, or is already in the wanted state.
    fn tolerate(
        &self,
        error: TartError,
        name: &VmName,
        is_done: impl Fn(&VmInfo) -> bool,
    ) -> Result<(), TartError> {
        let vms = tart::list(self.runner)?;
        let found = vms
            .iter()
            .find(|vm| vm.is_local() && vm.name == name.as_str());
        match found {
            Some(vm) if !is_done(vm) => Err(error),
            _ => Ok(()),
        }
    }
}

// Errs toward "alive": only a definite "no such process" marks a VM as abandoned.
fn is_process_alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return true;
    };
    // SAFETY: signal 0 only tests whether the process exists.
    let result = unsafe { libc::kill(pid, 0) };
    result == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::command::fake::FakeRunner;

    const LIST: &str = "tart list --format json";
    const NAME: &str = "sour-run-42-0123abcd";

    fn throwaway() -> ThrowawayName {
        ThrowawayName::parse(NAME).unwrap()
    }

    fn entry(name: &str, running: bool) -> String {
        format!(r#"{{"Name":"{name}","Source":"local","Running":{running}}}"#)
    }

    fn failing(command: &str, vms: &[String]) -> FakeRunner {
        FakeRunner::default()
            .fails(&format!("tart {command} {NAME}"), "nope")
            .succeeds(LIST, &format!("[{}]", vms.join(",")))
    }

    #[test]
    fn stop_and_delete_accept_a_vm_that_is_gone() {
        let runner = failing("stop", &[]);
        assert!(Vms::new(&runner).stop(throwaway().name()).is_ok());
        let runner = failing("delete", &[]);
        assert!(Vms::new(&runner).delete(&throwaway()).is_ok());
    }

    #[test]
    fn stop_accepts_a_stopped_vm_but_not_a_running_one() {
        let runner = failing("stop", &[entry(NAME, false)]);
        assert!(Vms::new(&runner).stop(throwaway().name()).is_ok());
        let runner = failing("stop", &[entry(NAME, true)]);
        assert!(Vms::new(&runner).stop(throwaway().name()).is_err());
    }

    #[test]
    fn delete_fails_while_the_vm_remains() {
        let runner = failing("delete", &[entry(NAME, false)]);
        assert!(Vms::new(&runner).delete(&throwaway()).is_err());
    }

    #[test]
    fn remove_stops_then_deletes() {
        let runner = FakeRunner::default()
            .succeeds(&format!("tart stop {NAME}"), "")
            .succeeds(&format!("tart delete {NAME}"), "");
        Vms::new(&runner).remove(&throwaway()).unwrap();
        assert_eq!(
            runner.calls(),
            [format!("tart stop {NAME}"), format!("tart delete {NAME}")]
        );
    }

    fn golden() -> VmName {
        VmName::new("gold").unwrap()
    }

    fn images(names: &[&str]) -> FakeRunner {
        let vms: Vec<String> = names.iter().map(|name| entry(name, false)).collect();
        FakeRunner::default().succeeds(LIST, &format!("[{}]", vms.join(",")))
    }

    #[test]
    fn promoting_sets_the_old_image_aside_until_the_vm_has_its_name() {
        let runner = images(&["gold"])
            .succeeds("tart rename gold gold-replaced", "")
            .succeeds(&format!("tart rename {NAME} gold"), "")
            .succeeds("tart delete gold-replaced", "");
        let left = Vms::new(&runner).promote(&throwaway(), &golden()).unwrap();
        assert_eq!(left, None);
        assert_eq!(
            runner.calls()[1..],
            [
                "tart rename gold gold-replaced".to_owned(),
                format!("tart rename {NAME} gold"),
                "tart delete gold-replaced".to_owned(),
            ]
        );
    }

    #[test]
    fn a_failed_promotion_puts_the_old_image_back() {
        let runner = images(&["gold"])
            .succeeds("tart rename gold gold-replaced", "")
            .fails(&format!("tart rename {NAME} gold"), "nope")
            .succeeds("tart rename gold-replaced gold", "");
        assert!(Vms::new(&runner).promote(&throwaway(), &golden()).is_err());
        assert_eq!(
            runner.calls().last().map(String::as_str),
            Some("tart rename gold-replaced gold")
        );
    }

    #[test]
    fn a_new_image_only_needs_the_rename() {
        let runner = images(&[]).succeeds(&format!("tart rename {NAME} gold"), "");
        Vms::new(&runner).promote(&throwaway(), &golden()).unwrap();
        assert_eq!(runner.calls().len(), 2);
    }

    #[test]
    fn leftovers_are_only_abandoned_throwaways() {
        let vms = [
            entry(NAME, false),
            entry("sour-run-7-0123abcd", true),
            entry("sour-golden-base", false),
        ];
        let runner = FakeRunner::default().succeeds(LIST, &format!("[{}]", vms.join(",")));
        let leftovers = Vms::new(&runner).leftovers_where(|pid| pid == 7).unwrap();
        assert_eq!(leftovers, [throwaway()]);
    }

    #[test]
    fn this_process_is_alive() {
        assert!(is_process_alive(std::process::id()));
    }

    /// Run by hand with `SOUR_TEST_IMAGE=<image> cargo test real_vm -- --ignored --nocapture`.
    #[test]
    #[ignore = "starts a real VM"]
    fn real_vm_lifecycle() {
        use std::os::unix::net::UnixDatagram;
        use std::path::Path;
        use std::thread;
        use std::time::Duration;

        use crate::feature::command::SystemRunner;
        use crate::feature::vm::{Display, RunOptions};

        let image = VmName::new(std::env::var("SOUR_TEST_IMAGE").unwrap()).unwrap();
        let vms = Vms::new(&SystemRunner);
        let vm = ThrowawayName::generate();
        vms.clone_vm(&image, vm.name()).unwrap();
        println!("cloned {}", vm.name().as_str());

        let (host, guest) = UnixDatagram::pair().unwrap();
        let mut options = RunOptions::new(vm.name().clone(), guest);
        options.display = Display::Headless;
        let (mut child, _guard) = options.spawn(Path::new(TART)).unwrap();
        host.set_read_timeout(Some(Duration::from_secs(120)))
            .unwrap();
        let mut frame = [0; 2048];
        let received = host.recv(&mut frame);
        thread::sleep(Duration::from_secs(5));
        let running = child.try_wait().unwrap().is_none();

        vms.remove(&vm).unwrap();
        child.wait().unwrap();
        vms.remove(&vm).unwrap();
        println!("first guest frame: {received:?} bytes; was running: {running}");
        assert!(running && received.is_ok());
        assert!(!vms.leftovers_where(|_| false).unwrap().contains(&vm));
    }
}
