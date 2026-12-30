use std::cell::RefCell;
use std::io;
use std::net::SocketAddr;
use std::os::unix::net::UnixDatagram;

use tokio::sync::watch;

use super::*;
use crate::feature::command::fake::FakeRunner;
use crate::feature::image::definition;
use crate::feature::network::NetworkError;
use crate::feature::proxy::fake::FakeProxy;

/// Records what the guest was asked to do.
struct Guest {
    events: RefCell<Vec<String>>,
    /// A step containing this fails.
    failing: &'static str,
    shutdown: watch::Sender<bool>,
    links: RefCell<Vec<UnixDatagram>>,
}

impl Guest {
    fn new(failing: &'static str) -> Self {
        Self {
            events: RefCell::default(),
            failing,
            shutdown: watch::Sender::new(false),
            links: RefCell::default(),
        }
    }

    fn add(&self, event: &str) {
        self.events.borrow_mut().push(event.to_owned());
    }
}

struct Quiet;

impl Network for Quiet {
    async fn wait_failure(&mut self) -> String {
        std::future::pending().await
    }
}

struct Running(watch::Receiver<bool>);

impl Vm for Running {
    async fn wait(&mut self) -> Result<(), String> {
        let _ = self.0.wait_for(|&ended| ended).await;
        Ok(())
    }

    fn kill(&mut self) {}
}

impl Machine for Guest {
    type Network = Quiet;
    type Vm = Running;

    fn network(&self, _proxy: SocketAddr) -> Result<(Quiet, UnixDatagram), NetworkError> {
        let (host, guest) = UnixDatagram::pair().map_err(NetworkError::Socket)?;
        self.links.borrow_mut().push(host);
        Ok((Quiet, guest))
    }

    fn boot(&self, _options: RunOptions) -> io::Result<Running> {
        self.add("boot");
        Ok(Running(self.shutdown.subscribe()))
    }

    async fn wait_ready(&self, _name: &VmName) {}

    async fn apply(&self, _name: &VmName, _script: &str) -> Result<(), String> {
        Ok(())
    }

    async fn execute(&self, _name: &VmName, script: &str) -> Result<(), String> {
        self.add(script);
        if !self.failing.is_empty() && script.contains(self.failing) {
            return Err("exit status: 1".to_owned());
        }
        Ok(())
    }

    async fn shut_down(&self, _name: &VmName) -> Result<(), String> {
        self.add("shut down");
        self.shutdown.send_replace(true);
        Ok(())
    }
}

async fn install_with(guest: &Guest, runner: &FakeRunner) -> Result<(), ImageError> {
    let text = "version = 1\nname = 'dev'\nscripts = ['one', 'two']";
    let definition = definition::parse(text, &|path| Ok(path.display().to_string())).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let setup = Setup {
        name: VmName::new("dev-building").unwrap(),
        definition,
        run_id: "image-build-1-1".to_owned(),
        image: "dev".to_owned(),
        policy: "dev.toml".to_owned(),
        data_dir: dir.path().to_owned(),
        log_dir: dir.path().to_owned(),
    };
    setup.run(&FakeProxy::new(), guest, runner).await
}

#[tokio::test]
async fn runs_each_step_and_then_shuts_down() {
    let guest = Guest::new("");
    install_with(&guest, &FakeRunner::default()).await.unwrap();
    assert_eq!(*guest.events.borrow(), ["boot", "one", "two", "shut down"]);
}

#[tokio::test]
async fn a_failed_step_stops_the_vm_and_the_rest() {
    let guest = Guest::new("one");
    // The stop is what ends the fake VM, as it would a real one.
    let runner = FakeRunner::default().succeeds("tart stop dev-building", "");
    guest.shutdown.send_replace(false);
    let shutdown = guest.shutdown.clone();
    let stopped = async {
        while runner.calls().is_empty() {
            tokio::task::yield_now().await;
        }
        shutdown.send_replace(true);
    };
    let (outcome, ()) = tokio::join!(install_with(&guest, &runner), stopped);
    let message = outcome.unwrap_err().to_string();
    assert!(message.contains("running one"), "{message}");
    assert_eq!(*guest.events.borrow(), ["boot", "one"]);
}
