//! Editing the policy during a run.

use super::*;

const POLICY: &str = "version = 1\n[[allow]]\nhost = 'a.com'\n";
const TIMEOUT: Duration = Duration::from_secs(5);

impl Fixture {
    /// Runs with `POLICY`. Once the VM is up, calls `edit`, which changes files and says how many
    /// reloads it expects. The run ends when that many happened, or `wait` says so.
    async fn edit_during_run(&self, edit: impl FnOnce(&Fixture), wait: impl Fn(&Fixture) -> bool) {
        fs::write(self.request.policy.path(), POLICY).unwrap();
        let trigger = async {
            self.wait_for(|| {
                self.journal
                    .events()
                    .iter()
                    .any(|e| e.starts_with("tart run"))
            })
            .await;
            edit(self);
            self.wait_for(|| wait(self)).await;
            self.machine.shut_down();
        };
        tokio::join!(self.run(), trigger).0.unwrap();
    }

    async fn wait_for(&self, condition: impl Fn() -> bool) {
        let waiting = async {
            while !condition() {
                time::sleep(Duration::from_millis(5)).await;
            }
        };
        time::timeout(TIMEOUT, waiting).await.expect("timed out");
    }

    fn policy_file(&self) -> std::path::PathBuf {
        self.request.policy.path().to_owned()
    }

    fn said_so(&self, text: &str) -> bool {
        said(&self.journal).iter().any(|said| said.contains(text))
    }
}

#[tokio::test]
async fn an_edit_is_applied_without_restarting_anything() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .edit_during_run(
            |fixture| {
                let edited = format!("{POLICY}[[allow]]\nhost = 'b.com'\n");
                fs::write(fixture.policy_file(), edited).unwrap();
            },
            |fixture| !fixture.proxy.reloads().is_empty(),
        )
        .await;
    let reloads = fixture.proxy.reloads();
    assert_eq!(reloads.len(), 1);
    assert_eq!(reloads[0].policy.allow.len(), 2);
    assert!(fixture.said_so("reloaded the policy"));
    let journal = fixture.journal.events();
    assert_eq!(
        journal.iter().filter(|e| e.starts_with("tart run")).count(),
        1
    );
    assert_eq!(journal.iter().filter(|e| *e == "proxy ready").count(), 1);
}

#[tokio::test]
async fn an_edit_of_an_included_file_is_applied() {
    let fixture = Fixture::new(Fail::Nothing);
    let part = fixture.dir.path().join("part.toml");
    fs::write(&part, "version = 1\n").unwrap();
    fs::write(
        fixture.policy_file(),
        format!("include = ['part.toml']\n{POLICY}"),
    )
    .unwrap();
    fixture
        .edit_during_run_keeping_policy(|_| {
            fs::write(&part, "version = 1\n[[allow]]\nhost = 'c.com'\n").unwrap()
        })
        .await;
    assert_eq!(fixture.proxy.reloads()[0].policy.allow.len(), 2);
}

impl Fixture {
    /// Like `edit_during_run`, without writing `POLICY` first, and for one reload.
    async fn edit_during_run_keeping_policy(&self, edit: impl FnOnce(&Fixture)) {
        let trigger = async {
            self.wait_for(|| {
                self.journal
                    .events()
                    .iter()
                    .any(|e| e.starts_with("tart run"))
            })
            .await;
            edit(self);
            self.wait_for(|| !self.proxy.reloads().is_empty()).await;
            self.machine.shut_down();
        };
        tokio::join!(self.run(), trigger).0.unwrap();
    }
}

#[tokio::test]
async fn a_policy_that_does_not_load_leaves_the_old_one_and_says_so() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .edit_during_run(
            |fixture| fs::write(fixture.policy_file(), "version = 1\n[[allow]\n").unwrap(),
            |fixture| fixture.said_so("did not reload the policy"),
        )
        .await;
    assert!(fixture.proxy.reloads().is_empty());
    assert!(fixture.said_so("the previous one stays in force"));
    assert_eq!(recorded(&fixture, "policy_reload_failed").await.len(), 1);
}

#[tokio::test]
async fn a_policy_that_does_not_compile_leaves_the_old_one() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .edit_during_run(
            |fixture| {
                let wrong = "version = 1\n[[allow]]\nhost = 'a.com'\nports = [0]\n";
                fs::write(fixture.policy_file(), wrong).unwrap();
            },
            |fixture| fixture.said_so("did not reload the policy"),
        )
        .await;
    assert!(fixture.proxy.reloads().is_empty());
}

#[tokio::test]
async fn a_secret_that_cannot_be_read_leaves_the_old_policy() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .edit_during_run(
            |fixture| {
                let inject =
                    "[[inject]]\nhost = 'a.com'\nheader = 'X-Key'\nvalue = '${{env:MISSING}}'\n";
                fs::write(fixture.policy_file(), format!("{POLICY}{inject}")).unwrap();
            },
            |fixture| fixture.said_so("did not reload the policy"),
        )
        .await;
    assert!(fixture.proxy.reloads().is_empty());
    assert!(fixture.said_so("MISSING"));
}

#[tokio::test]
async fn new_inject_rules_get_their_values() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .edit_during_run(
            |fixture| {
                let inject =
                    "[[inject]]\nhost = 'a.com'\nheader = 'X-Key'\nvalue = '${{env:KEY}}'\n";
                fs::write(fixture.policy_file(), format!("{POLICY}{inject}")).unwrap();
            },
            |fixture| !fixture.proxy.reloads().is_empty(),
        )
        .await;
    let reload = fixture.proxy.reloads().remove(0);
    assert_eq!(reload.policy.inject.len(), 1);
    let value = reload.injector.value("a.com", "X-Key").await.unwrap();
    assert_eq!(value, Secret::new("hunter2".to_owned()));
}

#[tokio::test]
async fn saving_the_same_policy_again_does_nothing() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .edit_during_run(
            |fixture| fs::write(fixture.policy_file(), POLICY).unwrap(),
            |_| true,
        )
        .await;
    time::sleep(Duration::from_millis(50)).await;
    assert!(fixture.proxy.reloads().is_empty());
}

#[tokio::test]
async fn changed_variables_are_said_to_need_a_new_run() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .edit_during_run(
            |fixture| {
                fs::write(fixture.policy_file(), format!("{POLICY}[env]\nA = 'b'\n")).unwrap()
            },
            |fixture| !fixture.proxy.reloads().is_empty(),
        )
        .await;
    assert!(fixture.said_so("[env] changed"));
}

#[tokio::test]
async fn allowing_every_host_is_said_again() {
    let fixture = Fixture::new(Fail::Nothing);
    fixture
        .edit_during_run(
            |fixture| {
                fs::write(
                    fixture.policy_file(),
                    "version = 1\n[[allow]]\nhost = '*'\n",
                )
                .unwrap()
            },
            |fixture| !fixture.proxy.reloads().is_empty(),
        )
        .await;
    assert!(fixture.said_so("allows every host name"));
}

/// The rows of this run's request log with this event.
async fn recorded(fixture: &Fixture, event: &str) -> Vec<String> {
    use sqlx::sqlite::SqliteConnectOptions;
    use sqlx::{ConnectOptions, Row};
    let path = crate::feature::request_log::db_path(&fixture.dir.path().join("data"));
    let mut connection = SqliteConnectOptions::new()
        .filename(path)
        .connect()
        .await
        .unwrap();
    let rows = sqlx::query("SELECT reason FROM requests WHERE event = ?")
        .bind(event)
        .fetch_all(&mut connection)
        .await
        .unwrap();
    rows.iter().map(|row| row.get("reason")).collect()
}
