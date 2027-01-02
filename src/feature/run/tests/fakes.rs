use std::cell::RefCell;
use std::io::{self, Write};
use std::net::SocketAddr;
use std::os::unix::net::UnixDatagram;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use tokio::sync::watch;

use crate::feature::command::{CommandError, CommandOutput, CommandRunner};
use crate::feature::machine::{Machine, Network, Vm};
use crate::feature::network::NetworkError;
use crate::feature::proxy::fake::{FakeHandle, FakeProxy, FakeReloader, Reloaded};
use crate::feature::proxy::{Proxy, ProxyConfig, ProxyError, ProxyHandle};
use crate::feature::run::save::GUEST_STOPPED;
use crate::feature::secrets::Injector;
use crate::feature::vm::{RunOptions, VmName};

/// Which step goes wrong.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fail {
    Nothing,
    Checks,
    Proxy,
    Clone,
    Network,
    Spawn,
    VmExit,
    Delete,
    Apply,
    /// Setting the variables never finishes.
    ApplyHangs,
    /// The guest's volumes do not mount.
    Mount,
    /// The guest is asked to shut down and does not.
    ShutdownHangs,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Journal(Arc<Mutex<Vec<String>>>);

impl Journal {
    pub(super) fn add(&self, event: &str) {
        self.0.lock().unwrap().push(event.to_owned());
    }

    pub(super) fn events(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    pub(super) fn contains(&self, event: &str) -> bool {
        self.count(event) > 0
    }

    pub(super) fn count(&self, event: &str) -> usize {
        self.events().iter().filter(|found| *found == event).count()
    }
}

/// Stands in for `tart` and `mitmdump`. Records `tart` subcommands that change something.
pub(super) struct TestRunner {
    journal: Journal,
    fail: Fail,
    vms: String,
    signal: RefCell<Option<watch::Sender<bool>>>,
}

impl TestRunner {
    pub(super) fn new(journal: &Journal, fail: Fail) -> Self {
        let golden = r#"{"Name":"gold","Source":"local","Running":false}"#;
        let vms = if fail == Fail::Checks {
            "[]".to_owned()
        } else {
            format!("[{golden}]")
        };
        Self {
            journal: journal.clone(),
            fail,
            vms,
            signal: RefCell::new(None),
        }
    }

    /// Also lists a VM whose owning process cannot exist.
    pub(super) fn with_leftover(journal: &Journal) -> Self {
        let mut runner = Self::new(journal, Fail::Nothing);
        let leftover =
            r#"{"Name":"sour-run-2147483000-0123abcd","Source":"local","Running":false}"#;
        runner.vms = runner.vms.replace(']', &format!(",{leftover}]"));
        runner
    }

    /// Sends a signal while the clone is being made.
    pub(super) fn signal_on_clone(&self, signal: &watch::Sender<bool>) {
        self.signal.replace(Some(signal.clone()));
    }

    // A VM that could not be deleted is still listed.
    fn list(&self, deleting: Option<&str>) -> String {
        match deleting {
            Some(name) => format!(r#"[{{"Name":"{name}","Source":"local","Running":false}}]"#),
            None => self.vms.clone(),
        }
    }
}

impl CommandRunner for TestRunner {
    fn run(&self, program: &str, args: &[&str]) -> Result<CommandOutput, CommandError> {
        let mut success = true;
        let stdout = match (program, args) {
            ("tart", ["--version"]) => "2.43.0".to_owned(),
            ("mitmdump", ["--version"]) => "Mitmproxy: 12.3.2".to_owned(),
            ("mitmdump", ["-n", ..]) => String::new(),
            ("tart", ["list", ..]) => {
                let events = self.journal.events();
                let stuck = events.iter().find_map(|event| event.strip_prefix("stuck "));
                self.list(stuck)
            }
            ("tart", [command, rest @ ..]) => {
                self.journal.add(&format!("tart {command}"));
                if *command == "clone"
                    && let Some(signal) = self.signal.take()
                {
                    signal.send_replace(true);
                }
                if *command == "delete" && self.fail == Fail::Delete {
                    self.journal.add(&format!("stuck {}", rest[0]));
                    success = false;
                }
                success &= !(*command == "clone" && self.fail == Fail::Clone);
                String::new()
            }
            _ => return Err(CommandError::NotFound(program.to_owned())),
        };
        Ok(CommandOutput {
            success,
            stdout,
            stderr: "scripted failure".to_owned(),
        })
    }
}

pub(super) struct TestProxy {
    journal: Journal,
    inner: FakeProxy,
    injector: Mutex<Option<Arc<Injector>>>,
}

impl TestProxy {
    pub(super) fn new(journal: &Journal, fail: Fail) -> Self {
        let inner = if fail == Fail::Proxy {
            FakeProxy::failing()
        } else {
            FakeProxy::new()
        };
        Self {
            journal: journal.clone(),
            inner,
            injector: Mutex::default(),
        }
    }

    /// What the proxy was last given to ask for the values to inject.
    pub(super) fn injector(&self) -> Option<Arc<Injector>> {
        self.injector.lock().unwrap().clone()
    }

    /// Every reload the proxy took.
    pub(super) fn reloads(&self) -> Vec<Reloaded> {
        self.inner.reloads()
    }

    pub(super) fn crash(&self) {
        self.inner.crash();
    }
}

pub(super) struct TestHandle {
    journal: Journal,
    inner: FakeHandle,
}

impl Proxy for &TestProxy {
    type Handle = TestHandle;

    async fn start(&self, config: ProxyConfig) -> Result<TestHandle, ProxyError> {
        self.injector.lock().unwrap().clone_from(&config.injector);
        let inner = self.inner.start(config).await?;
        self.journal.add("proxy ready");
        Ok(TestHandle {
            journal: self.journal.clone(),
            inner,
        })
    }
}

impl ProxyHandle for TestHandle {
    type Reloader = FakeReloader;

    fn reloader(&self) -> FakeReloader {
        self.inner.reloader()
    }

    fn listen_addr(&self) -> SocketAddr {
        self.inner.listen_addr()
    }

    fn ca_cert_path(&self) -> &std::path::Path {
        self.inner.ca_cert_path()
    }

    async fn wait_exit(&mut self) -> String {
        self.inner.wait_exit().await
    }

    async fn stop(self) {
        self.journal.add("proxy stopped");
    }
}

pub(super) struct TestMachine {
    journal: Journal,
    fail: Fail,
    shutdown: watch::Sender<bool>,
    broken: watch::Sender<bool>,
    /// Whether the guest answers. It does not unless told to.
    ready: watch::Sender<bool>,
    /// What `tart run` prints.
    console: RefCell<String>,
    /// The scripts run in the guest.
    scripts: RefCell<Vec<String>>,
    /// Keeps the guest ends open for as long as a real `tart` would.
    links: Rc<RefCell<Vec<UnixDatagram>>>,
}

impl TestMachine {
    pub(super) fn new(journal: &Journal, fail: Fail) -> Self {
        Self {
            journal: journal.clone(),
            fail,
            shutdown: watch::Sender::new(fail == Fail::VmExit),
            broken: watch::Sender::new(false),
            ready: watch::Sender::new(false),
            console: RefCell::new(GUEST_STOPPED.to_owned()),
            scripts: RefCell::default(),
            links: Rc::default(),
        }
    }

    pub(super) fn shut_down(&self) {
        self.shutdown.send_replace(true);
    }

    /// Makes `tart run` print what it does when the host stops the VM, not the guest.
    pub(super) fn stops_from_the_host(&self) {
        self.console.replace("Stopping VM...".to_owned());
    }

    pub(super) fn scripts(&self) -> Vec<String> {
        self.scripts.borrow().clone()
    }

    pub(super) fn answer(&self) {
        self.ready.send_replace(true);
    }

    pub(super) fn break_network(&self) {
        self.broken.send_replace(true);
    }
}

pub(super) struct TestNetwork(watch::Receiver<bool>);

pub(super) struct TestVm {
    exit: watch::Receiver<bool>,
    journal: Journal,
    fails: bool,
}

impl Network for TestNetwork {
    async fn wait_failure(&mut self) -> String {
        let _ = self.0.wait_for(|&broken| broken).await;
        "scripted failure".to_owned()
    }
}

impl Vm for TestVm {
    async fn wait(&mut self) -> Result<(), String> {
        // `tart stop` ends the process, as does a shutdown from inside.
        while !*self.exit.borrow() && !self.journal.contains("tart stop") {
            tokio::task::yield_now().await;
        }
        if self.fails {
            Err("exit status: 1".to_owned())
        } else {
            Ok(())
        }
    }

    fn kill(&mut self) {}
}

impl Machine for &TestMachine {
    type Network = TestNetwork;
    type Vm = TestVm;

    fn network(&self, proxy: SocketAddr) -> Result<(TestNetwork, UnixDatagram), NetworkError> {
        if self.fail == Fail::Network {
            return Err(NetworkError::NotLoopback(proxy));
        }
        self.journal.add("network");
        let (host, guest) = UnixDatagram::pair().map_err(NetworkError::Socket)?;
        self.links.borrow_mut().push(host);
        Ok((TestNetwork(self.broken.subscribe()), guest))
    }

    fn boot(&self, options: RunOptions) -> io::Result<TestVm> {
        if self.fail == Fail::Spawn {
            return Err(io::Error::other("scripted failure"));
        }
        self.journal.add("tart run");
        if let Some(mut log) = options.output {
            writeln!(log, "{}", self.console.borrow())?;
        }
        Ok(TestVm {
            exit: self.shutdown.subscribe(),
            journal: self.journal.clone(),
            fails: self.fail == Fail::VmExit,
        })
    }

    async fn wait_ready(&self, _name: &VmName) {
        self.journal.add("waiting for the guest");
        let _ = self.ready.subscribe().wait_for(|&ready| ready).await;
    }

    async fn apply(&self, _name: &VmName, script: &str) -> Result<(), String> {
        let mounting = script.contains("did not mount");
        self.journal.add(if mounting {
            "check volumes"
        } else {
            "apply env"
        });
        self.scripts.borrow_mut().push(script.to_owned());
        match self.fail {
            Fail::Apply => Err("scripted failure".to_owned()),
            Fail::Mount if mounting => Err("scripted failure".to_owned()),
            Fail::ApplyHangs => std::future::pending().await,
            _ => Ok(()),
        }
    }

    async fn execute(&self, _name: &VmName, _script: &str) -> Result<(), String> {
        Ok(())
    }

    async fn shut_down(&self, _name: &VmName) -> Result<(), String> {
        self.journal.add("shut down guest");
        if self.fail == Fail::ShutdownHangs {
            std::future::pending::<()>().await;
        }
        self.shutdown.send_replace(true);
        Err("the connection dropped".to_owned())
    }
}
