//! Running a script that has its own cleanup to do on Ctrl-C.
//!
//! A terminal's Ctrl-C reaches both the script and `sour`. If `sour` ended first, the watchdog
//! would cut the script's cleanup short, so `sour` waits for it and only then ends as it was told.

use std::io;
use std::process::{Command, ExitStatus};
use std::ptr;
use std::sync::atomic::{AtomicI32, Ordering};

use crate::feature::watchdog::{self, Scope};

/// What a terminal sends to everything in its foreground. `SIGTERM` is sent to one process, so it
/// still ends `sour` at once, and the watchdog then ends the script.
const DEFERRED: [libc::c_int; 2] = [libc::SIGINT, libc::SIGHUP];

/// The signal that arrived while waiting, or 0.
static ARRIVED: AtomicI32 = AtomicI32::new(0);

extern "C" fn note(signal: libc::c_int) {
    ARRIVED.store(signal, Ordering::SeqCst);
}

/// Runs `script` in `sour`'s process group and waits for it.
pub(super) fn run_script(script: &mut Command) -> io::Result<ExitStatus> {
    wait_through(|| {
        let watch = watchdog::watch(script, Scope::Tree)?;
        let mut child = script.spawn()?;
        let guard = watch.guard(child.id());
        let status = child.wait()?;
        guard.release();
        Ok(status)
    })
}

/// Holds back the [`DEFERRED`] signals until `work` is done, then acts on one that arrived.
fn wait_through<T>(work: impl FnOnce() -> T) -> T {
    let previous = DEFERRED.map(defer);
    let result = work();
    for (signal, action) in DEFERRED.into_iter().zip(previous) {
        // SAFETY: restores what `sigaction` reported for this signal.
        unsafe { libc::sigaction(signal, &action, ptr::null_mut()) };
    }
    let arrived = ARRIVED.swap(0, Ordering::SeqCst);
    if arrived != 0 {
        // SAFETY: `raise` takes no pointers.
        unsafe { libc::raise(arrived) };
    }
    result
}

/// Replaces the action of `signal` with one that only notes it, and returns the old one. A signal
/// that was ignored stays ignored. Children get the default action back when they exec.
fn defer(signal: libc::c_int) -> libc::sigaction {
    // SAFETY: all zeroes is a valid `sigaction`: no flags, an empty mask and the default action.
    let mut previous: libc::sigaction = unsafe { std::mem::zeroed() };
    // SAFETY: only reads the current action.
    unsafe { libc::sigaction(signal, ptr::null(), &mut previous) };
    if previous.sa_sigaction != libc::SIG_IGN {
        let handler: extern "C" fn(libc::c_int) = note;
        // SAFETY: as above.
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        action.sa_sigaction = handler as libc::sighandler_t;
        action.sa_flags = libc::SA_RESTART;
        // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
        unsafe { libc::sigaction(signal, &action, ptr::null_mut()) };
    }
    previous
}

#[cfg(test)]
mod tests {
    use std::env;
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    const CHILD: &str = "SOUR_INTERRUPT_TEST_CHILD";

    /// Not a test of its own: the process that the test below watches.
    #[test]
    fn interrupted() {
        if env::var_os(CHILD).is_none() {
            return;
        }
        wait_through(|| {
            // SAFETY: `raise` takes no pointers.
            unsafe { libc::raise(libc::SIGINT) };
            println!("still waiting");
        });
        println!("not reached");
    }

    #[test]
    fn an_interrupt_takes_effect_once_the_work_is_done() {
        let output = Command::new(env::current_exe().unwrap())
            .args(["--exact", "feature::interrupt::tests::interrupted"])
            .arg("--nocapture")
            .env(CHILD, "1")
            .output()
            .unwrap();
        let printed = String::from_utf8_lossy(&output.stdout);
        assert!(printed.contains("still waiting"), "{printed}");
        assert!(!printed.contains("not reached"), "{printed}");
        assert_eq!(output.status.signal(), Some(libc::SIGINT));
    }
}
