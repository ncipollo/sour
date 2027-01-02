//! The run flow against a fake proxy, command runner and machine, which all write to one journal.

mod fakes;
mod reload;
mod save;

use std::fs;
use std::time::Duration;

use tokio::sync::watch;
use tokio::{task, time};

use super::*;
use crate::feature::secrets::Secret;
use crate::feature::volume::VolumeMount;
use fakes::{Fail, Journal, TestMachine, TestProxy, TestRunner};

struct Fixture {
    dir: tempfile::TempDir,
    journal: Journal,
    runner: TestRunner,
    proxy: TestProxy,
    machine: TestMachine,
    signal: watch::Sender<bool>,
    request: RunRequest,
}

impl Fixture {
    fn new(fail: Fail) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let policy = dir.path().join("policy.toml");
        fs::write(&policy, "version = 1\n").unwrap();
        let journal = Journal::default();
        Self {
            runner: TestRunner::new(&journal, fail),
            proxy: TestProxy::new(&journal, fail),
            machine: TestMachine::new(&journal, fail),
            signal: watch::Sender::new(false),
            request: RunRequest {
                policy: Input::File(policy),
                refresh: Refresh::Fetch,
                image: Some("gold".to_owned()),
                volumes: Vec::new(),
                headless: true,
                clipboard: false,
                keep_vm: false,
                remove_leftovers: false,
                save: None,
            },
            journal,
            dir,
        }
    }

    async fn run(&self) -> Result<(), RunError> {
        let env = Env {
            runner: &self.runner,
            proxy: &self.proxy,
            machine: &self.machine,
            platform: Platform::new("macos", "aarch64"),
            data_dir: Some(self.dir.path().join("data")),
            variables: &|name| (name == "KEY").then(|| "hunter2".into()),
            notify: &|message| self.journal.add(&format!("said {message}")),
        };
        let signals = Signals::from_channel(self.signal.subscribe());
        execute(&env, &self.request, signals).await
    }

    /// Runs, and calls `event` once the VM is up.
    async fn run_until_booted(&self, event: impl FnOnce()) -> Result<(), RunError> {
        self.run_until("tart run", event).await
    }

    /// Runs, and calls `event` once the journal has an entry starting with `entry`.
    async fn run_until(&self, entry: &str, event: impl FnOnce()) -> Result<(), RunError> {
        let trigger = async {
            while !self.journal.events().iter().any(|e| e.starts_with(entry)) {
                task::yield_now().await;
            }
            event();
        };
        tokio::join!(self.run(), trigger).0
    }
}

const FULL_TEARDOWN: [&str; 3] = ["tart stop", "tart delete", "proxy stopped"];

fn assert_order(journal: &Journal, expected: &[&str]) {
    let events = journal.events();
    let mut rest = events.iter();
    for event in expected {
        assert!(
            rest.any(|found| found == event),
            "{event:?} is missing or out of order in {events:?}"
        );
    }
}

#[tokio::test]
async fn runs_in_order_and_cleans_up_after_a_shutdown() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .run_until_booted(|| fixture.machine.shut_down())
        .await
        .unwrap();
    assert_order(
        &fixture.journal,
        &[
            "proxy ready",
            "tart clone",
            "network",
            "tart run",
            "tart stop",
            "tart delete",
            "proxy stopped",
        ],
    );
}

/// What `sour` told the user.
fn said(journal: &Journal) -> Vec<String> {
    let events = journal.events();
    let said = events
        .iter()
        .filter_map(|event| event.strip_prefix("said "));
    said.map(str::to_owned).collect()
}

#[tokio::test]
async fn names_the_vm_and_says_when_it_is_ready() {
    for headless in [true, false] {
        let mut fixture = Fixture::new(Fail::Nothing);
        fixture.request.headless = headless;
        fixture.machine.answer();
        fixture
            .run_until("said VM ready", || fixture.machine.shut_down())
            .await
            .unwrap();
        let said = said(&fixture.journal);
        assert!(said[0].starts_with("started VM sour-run-"), "{said:?}");
        assert_eq!(said[1..], ["VM ready"]);
        assert_order(&fixture.journal, &["tart run", "waiting for the guest"]);
        assert_order(&fixture.journal, &FULL_TEARDOWN);
    }
}

#[tokio::test]
async fn a_guest_that_never_answers_does_not_hold_up_the_run() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .run_until("waiting for the guest", || fixture.machine.shut_down())
        .await
        .unwrap();
    assert!(!said(&fixture.journal).contains(&"VM ready".to_owned()));
    assert_order(&fixture.journal, &FULL_TEARDOWN);
}

type Event = fn(&Fixture);

#[tokio::test]
async fn failures_are_noticed_while_waiting_for_the_guest() {
    let cases: [(Event, &str); 3] = [
        (|f| f.proxy.crash(), "the proxy stopped"),
        (|f| f.machine.break_network(), "the network failed"),
        (
            |f| {
                f.signal.send_replace(true);
            },
            "interrupted",
        ),
    ];
    for (event, message) in cases {
        let fixture = Fixture::new(Fail::Nothing);
        let error = fixture
            .run_until("waiting for the guest", || event(&fixture))
            .await
            .unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
        assert_order(&fixture.journal, &FULL_TEARDOWN);
    }
}

#[tokio::test]
async fn says_when_the_policy_allows_every_host() {
    let fixture = Fixture::new(Fail::Nothing);
    let policy = "version = 1\n[[allow]]\nhost = '*'\n";
    fs::write(fixture.request.policy.path(), policy).unwrap();
    fixture
        .run_until_booted(|| fixture.machine.shut_down())
        .await
        .unwrap();
    let said = said(&fixture.journal);
    assert!(said[0].contains("allows every host name"), "{said:?}");
}

fn env_policy(fixture: &Fixture) {
    let policy = "version = 1\n[env]\nTOKEN = 'placeholder'\n";
    fs::write(fixture.request.policy.path(), policy).unwrap();
}

#[tokio::test]
async fn sets_the_variables_before_saying_ready() {
    let fixture = Fixture::new(Fail::Nothing);
    env_policy(&fixture);
    fixture.machine.answer();
    fixture
        .run_until("said VM ready", || fixture.machine.shut_down())
        .await
        .unwrap();
    assert_order(&fixture.journal, &["apply env", "said VM ready"]);
    let scripts = fixture.machine.scripts();
    assert!(scripts[0].contains("export TOKEN='placeholder'"));
}

#[tokio::test]
async fn nothing_is_run_in_the_guest_without_variables() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture.machine.answer();
    fixture
        .run_until("said VM ready", || fixture.machine.shut_down())
        .await
        .unwrap();
    assert!(!fixture.journal.contains("apply env"));
}

#[tokio::test]
async fn variables_that_cannot_be_set_end_the_run() {
    let fixture = Fixture::new(Fail::Apply);
    env_policy(&fixture);
    fixture.machine.answer();
    let error = fixture.run().await.unwrap_err();
    assert!(matches!(error, RunError::GuestEnv(_)), "{error}");
    assert!(!fixture.journal.contains("said VM ready"));
    assert_order(&fixture.journal, &FULL_TEARDOWN);
}

#[tokio::test]
async fn a_signal_interrupts_setting_the_variables() {
    let fixture = Fixture::new(Fail::ApplyHangs);
    env_policy(&fixture);
    fixture.machine.answer();
    let error = fixture
        .run_until("apply env", || {
            fixture.signal.send_replace(true);
        })
        .await
        .unwrap_err();
    assert!(matches!(error, RunError::Interrupted), "{error}");
    assert_order(&fixture.journal, &FULL_TEARDOWN);
}

#[tokio::test]
async fn a_dead_proxy_removes_the_vm() {
    let fixture = Fixture::new(Fail::Nothing);
    let error = fixture
        .run_until_booted(|| fixture.proxy.crash())
        .await
        .unwrap_err();
    assert!(matches!(error, RunError::ProxyDied(_)), "{error}");
    assert_order(&fixture.journal, &FULL_TEARDOWN);
}

#[tokio::test]
async fn a_failed_network_removes_the_vm() {
    let fixture = Fixture::new(Fail::Nothing);
    let error = fixture
        .run_until_booted(|| fixture.machine.break_network())
        .await
        .unwrap_err();
    assert!(matches!(error, RunError::NetworkDied(_)), "{error}");
    assert_order(&fixture.journal, &FULL_TEARDOWN);
}

#[tokio::test]
async fn a_signal_removes_the_vm() {
    let fixture = Fixture::new(Fail::Nothing);
    let error = fixture
        .run_until_booted(|| {
            fixture.signal.send_replace(true);
        })
        .await
        .unwrap_err();
    assert!(matches!(error, RunError::Interrupted), "{error}");
    assert_order(&fixture.journal, &FULL_TEARDOWN);
}

#[tokio::test]
async fn a_signal_before_the_vm_boots_stops_the_run() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture.runner.signal_on_clone(&fixture.signal);
    let error = fixture.run().await.unwrap_err();
    assert!(matches!(error, RunError::Interrupted), "{error}");
    assert!(!fixture.journal.contains("tart run"));
    assert_order(&fixture.journal, &FULL_TEARDOWN);
}

#[tokio::test]
async fn each_failure_tears_down_what_exists() {
    let cases: [(Fail, &[&str], &[&str]); 6] = [
        (
            Fail::Checks,
            &[],
            &["proxy ready", "tart clone", "tart delete"],
        ),
        (Fail::Proxy, &[], &["tart clone", "tart run", "tart delete"]),
        (Fail::Clone, &FULL_TEARDOWN, &["network", "tart run"]),
        (Fail::Network, &FULL_TEARDOWN, &["tart run"]),
        (Fail::Spawn, &FULL_TEARDOWN, &[]),
        (Fail::VmExit, &FULL_TEARDOWN, &[]),
    ];
    for (fail, expected, absent) in cases {
        let fixture = Fixture::new(fail);
        assert!(fixture.run().await.is_err(), "{fail:?}");
        assert_order(&fixture.journal, expected);
        for event in absent {
            assert!(!fixture.journal.contains(event), "{fail:?}: {event}");
        }
    }
}

#[tokio::test]
async fn a_bad_policy_creates_nothing() {
    let fixture = Fixture::new(Fail::Nothing);
    fs::write(fixture.request.policy.path(), "nope").unwrap();
    assert!(matches!(fixture.run().await, Err(RunError::Policy(_))));
    assert!(!fixture.journal.contains("proxy ready"));
    assert!(!fixture.journal.contains("tart clone"));
}

const INJECT: &str = "version = 1\n[[allow]]\nhost = 'a.com'\n\
    [[inject]]\nhost = 'a.com'\nheader = 'Authorization'\n";

fn inject_policy(fixture: &Fixture, value: &str) {
    let policy = format!("{INJECT}value = '{value}'\n");
    fs::write(fixture.request.policy.path(), policy).unwrap();
}

#[tokio::test]
async fn resolved_secrets_reach_the_proxy() {
    let fixture = Fixture::new(Fail::Nothing);
    inject_policy(&fixture, "Bearer ${{env:KEY}}");
    fixture
        .run_until_booted(|| fixture.machine.shut_down())
        .await
        .unwrap();
    let injector = fixture.proxy.injector().unwrap();
    let value = injector.value("a.com", "Authorization").await.unwrap();
    assert_eq!(value, Secret::new("Bearer hunter2".to_owned()));
}

#[tokio::test]
async fn an_unresolved_secret_creates_nothing() {
    for value in ["${{env:MISSING}}", "${{cmd:exit 1}}"] {
        let fixture = Fixture::new(Fail::Nothing);
        inject_policy(&fixture, value);
        assert!(matches!(fixture.run().await, Err(RunError::Secret(_))));
        assert!(!fixture.journal.contains("proxy ready"));
        assert!(!fixture.journal.contains("tart clone"));
        assert!(!fixture.dir.path().join("data/runs").exists());
    }
}

#[tokio::test]
async fn a_signal_interrupts_a_hanging_secret_command() {
    let fixture = Fixture::new(Fail::Nothing);
    let started = fixture.dir.path().join("started");
    let value = format!("${{{{cmd:touch \"{}\"; sleep 60}}}}", started.display());
    inject_policy(&fixture, &value);
    let trigger = async {
        while !started.exists() {
            time::sleep(Duration::from_millis(10)).await;
        }
        fixture.signal.send_replace(true);
    };
    let run = async { tokio::join!(fixture.run(), trigger).0 };
    let result = time::timeout(Duration::from_secs(20), run).await.unwrap();
    assert!(matches!(result, Err(RunError::Interrupted)), "{result:?}");
    assert!(!fixture.journal.contains("proxy ready"));
}

#[tokio::test]
async fn keep_vm_stops_but_does_not_delete() {
    let mut fixture = Fixture::new(Fail::Nothing);
    fixture.request.keep_vm = true;
    fixture
        .run_until_booted(|| fixture.machine.shut_down())
        .await
        .unwrap();
    assert!(fixture.journal.contains("tart stop"));
    assert!(!fixture.journal.contains("tart delete"));
}

#[tokio::test]
async fn a_vm_that_cannot_be_deleted_is_named() {
    let fixture = Fixture::new(Fail::Delete);
    let error = fixture
        .run_until_booted(|| fixture.machine.shut_down())
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("tart delete sour-run-"),
        "{error}"
    );
    assert!(fixture.journal.contains("proxy stopped"));
}

#[tokio::test]
async fn leftovers_are_removed_only_when_asked() {
    for remove in [false, true] {
        let mut fixture = Fixture::new(Fail::Checks);
        fixture.runner = TestRunner::with_leftover(&fixture.journal);
        fixture.request.remove_leftovers = remove;
        fixture
            .run_until_booted(|| fixture.machine.shut_down())
            .await
            .unwrap();
        let deletes = fixture.journal.count("tart delete");
        assert_eq!(deletes, if remove { 2 } else { 1 });
    }
}

/// Puts images where a run looks for them, and asks for them.
fn with_volumes(fixture: &mut Fixture, volumes: &[&str]) {
    let dir = fixture.dir.path().join("data/volumes");
    fs::create_dir_all(&dir).unwrap();
    for value in volumes {
        let mount: VolumeMount = value.parse().unwrap();
        fs::write(dir.join(format!("{}.asif", mount.name)), "").unwrap();
        fixture.request.volumes.push(mount);
    }
}

#[tokio::test]
async fn volumes_that_cannot_be_used_create_nothing() {
    let mut missing = Fixture::new(Fail::Nothing);
    missing.request.volumes = vec!["cache".parse().unwrap()];
    let mut repeated = Fixture::new(Fail::Nothing);
    with_volumes(&mut repeated, &["cache", "cache:ro"]);
    let mut busy = Fixture::new(Fail::Nothing);
    with_volumes(&mut busy, &["cache"]);
    let lock = fs::File::create(busy.dir.path().join("data/volumes/cache.lock")).unwrap();
    lock.lock().unwrap();

    for fixture in [missing, repeated, busy] {
        let error = fixture.run().await.unwrap_err();
        assert!(matches!(error, RunError::Volume(_)), "{error}");
        assert!(!fixture.journal.contains("proxy ready"));
        assert!(!fixture.journal.contains("tart clone"));
    }
}

#[tokio::test]
async fn volumes_are_mounted_before_the_variables_are_set() {
    let mut fixture = Fixture::new(Fail::Nothing);
    env_policy(&fixture);
    with_volumes(&mut fixture, &["cache", "repos:ro"]);
    fixture.machine.answer();
    fixture
        .run_until("said VM ready", || fixture.machine.shut_down())
        .await
        .unwrap();
    assert_order(
        &fixture.journal,
        &["check volumes", "apply env", "said VM ready"],
    );
    assert!(fixture.machine.scripts()[0].starts_with("for name in cache repos; do"));
    // It shut down by itself, so it is not asked to.
    assert!(!fixture.journal.contains("shut down guest"));
}

#[tokio::test]
async fn a_volume_that_does_not_mount_ends_the_run() {
    let mut fixture = Fixture::new(Fail::Mount);
    with_volumes(&mut fixture, &["cache"]);
    fixture.machine.answer();
    let error = fixture.run().await.unwrap_err();
    assert!(matches!(error, RunError::VolumeMount(_)), "{error}");
    assert!(!fixture.journal.contains("said VM ready"));
    assert_order(&fixture.journal, &["shut down guest", "tart stop"]);
}

#[tokio::test]
async fn a_writable_volume_shuts_the_guest_down_first() {
    let events: [Event; 3] = [
        |f| f.proxy.crash(),
        |f| f.machine.break_network(),
        |f| {
            f.signal.send_replace(true);
        },
    ];
    for event in events {
        let mut fixture = Fixture::new(Fail::Nothing);
        with_volumes(&mut fixture, &["cache"]);
        fixture.machine.answer();
        let result = fixture.run_until("said VM ready", || event(&fixture)).await;
        assert!(result.is_err());
        assert_order(&fixture.journal, &["shut down guest", "tart stop"]);
        assert_order(&fixture.journal, &FULL_TEARDOWN);
    }
}

#[tokio::test]
async fn a_guest_that_does_not_shut_down_is_stopped() {
    let mut fixture = Fixture::new(Fail::ShutdownHangs);
    with_volumes(&mut fixture, &["cache"]);
    fixture.machine.answer();
    let result = fixture
        .run_until("said VM ready", || {
            fixture.signal.send_replace(true);
        })
        .await;
    assert!(matches!(result, Err(RunError::Interrupted)));
    assert!(
        said(&fixture.journal)
            .iter()
            .any(|s| s.contains("may be lost"))
    );
    assert_order(&fixture.journal, &FULL_TEARDOWN);
}

#[tokio::test]
async fn the_guest_is_not_asked_to_shut_down_without_need() {
    // No volume, a read-only one, and a guest that never answered.
    let cases: [(&[&str], bool); 3] = [(&[], true), (&["cache:ro"], true), (&["cache"], false)];
    for (volumes, answers) in cases {
        let mut fixture = Fixture::new(Fail::Nothing);
        with_volumes(&mut fixture, volumes);
        if answers {
            fixture.machine.answer();
        }
        let entry = if answers {
            "said VM ready"
        } else {
            "waiting for the guest"
        };
        let result = fixture
            .run_until(entry, || {
                fixture.signal.send_replace(true);
            })
            .await;
        assert!(result.is_err());
        assert!(!fixture.journal.contains("shut down guest"), "{volumes:?}");
    }
}

fn request_for(policy: Input, image: Option<&str>) -> RunRequest {
    RunRequest {
        policy,
        refresh: Refresh::Fetch,
        image: image.map(str::to_owned),
        volumes: Vec::new(),
        headless: true,
        clipboard: false,
        keep_vm: false,
        remove_leftovers: false,
        save: None,
    }
}

#[test]
fn the_image_comes_from_the_flag_then_the_config_then_the_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sour.toml");
    fs::write(&path, "version = 1\n[run]\nimage = \"sour-mini\"\n").unwrap();
    let config = Input::Config(path);
    let resolve = |input: &Input, image| plan::resolve_image(&request_for(input.clone(), image));
    assert_eq!(resolve(&config, Some("flag")).unwrap(), "flag");
    assert_eq!(resolve(&config, None).unwrap(), "sour-mini");
    let file = Input::File(dir.path().join("policy.toml"));
    assert_eq!(resolve(&file, None).unwrap(), "sour-golden-base");
    let bare = dir.path().join("bare.toml");
    fs::write(&bare, "version = 1\n").unwrap();
    assert_eq!(
        resolve(&Input::Config(bare), None).unwrap(),
        "sour-golden-base"
    );
}
