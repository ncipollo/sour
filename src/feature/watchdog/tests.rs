use std::env;
use std::io::{BufRead, BufReader};
use std::process::{Child, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::*;

/// Set in the copy of the test binary that plays `sour`.
const PARENT: &str = "SOUR_WATCHDOG_TEST_PARENT";
/// Prints its own id and its child's, then waits.
const FAMILY: &str = "sleep 300 >/dev/null & echo \"pids $$ $!\"; wait";

/// Not a test of its own: the parent that the tests below kill.
#[test]
fn parent() {
    let Ok(mode) = env::var(PARENT) else { return };
    let scope = if mode == "tree" {
        Scope::Tree
    } else {
        Scope::Group
    };
    let mut command = Command::new("bash");
    command.args(["-c", FAMILY]);
    let watch = watch(&mut command, scope).unwrap();
    let mut child = command.spawn().unwrap();
    let guard = watch.guard(child.id());
    thread::sleep(Duration::from_secs(300));
    guard.release();
    child.wait().unwrap();
}

struct Family {
    parent: Child,
    ids: Vec<libc::pid_t>,
}

fn start_family(mode: &str) -> Family {
    let mut parent = Command::new(env::current_exe().unwrap())
        .args(["--exact", "feature::watchdog::tests::parent", "--nocapture"])
        .env(PARENT, mode)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let output = BufReader::new(parent.stdout.take().unwrap());
    let ids = output
        .lines()
        .map(Result::unwrap)
        .find_map(|line| line.split_once("pids ").map(|(_, ids)| ids.to_owned()))
        .unwrap();
    let ids = ids.split(' ').map(|id| id.parse().unwrap()).collect();
    Family { parent, ids }
}

fn alive(id: libc::pid_t) -> bool {
    // SAFETY: signal 0 only asks whether the process exists.
    unsafe { libc::kill(id, 0) == 0 }
}

fn all_end(ids: &[libc::pid_t]) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while ids.iter().any(|&id| alive(id)) {
        if Instant::now() > deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
    true
}

#[test]
fn a_child_and_grandchild_die_with_their_killed_parent() {
    for mode in ["group", "tree"] {
        let mut family = start_family(mode);
        assert!(family.ids.iter().all(|&id| alive(id)), "{mode}");
        // `SIGKILL`, which the parent cannot act on.
        family.parent.kill().unwrap();
        family.parent.wait().unwrap();
        assert!(all_end(&family.ids), "{mode}: {:?}", family.ids);
    }
}

#[test]
fn a_child_that_cannot_start_leaves_nothing_listed() {
    let mut command = Command::new("sour-no-such-program");
    let watch = watch(&mut command, Scope::Group).unwrap();
    assert!(command.spawn().is_err());
    drop(watch);
}

#[test]
fn dropping_a_guard_kills_the_child_and_grandchild() {
    for scope in [Scope::Group, Scope::Tree] {
        let mut command = Command::new("bash");
        command.args(["-c", FAMILY]).stdout(Stdio::piped());
        let watch = watch(&mut command, scope).unwrap();
        let mut child = command.spawn().unwrap();
        let guard = watch.guard(child.id());
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let grandchild = line.split_whitespace().last().unwrap().parse().unwrap();
        drop(guard);
        assert!(!child.wait().unwrap().success(), "{scope:?}");
        assert!(all_end(&[grandchild]), "{scope:?}");
    }
}
