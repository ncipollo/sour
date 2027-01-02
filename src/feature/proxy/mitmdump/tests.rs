use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use super::files::hex_sha256;
use super::*;
use crate::feature::policy::{CompiledInjection, CompiledPolicy, CompiledRule, compile, parse};
use crate::feature::secrets::Injector;

struct Fixture {
    dir: TempDir,
    config: ProxyConfig,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let config = ProxyConfig {
        listen: any_loopback_port(),
        policy: CompiledPolicy {
            version: 1,
            allow: Vec::new(),
            deny: Vec::new(),
            inject: Vec::new(),
        },
        injector: None,
        status_path: dir.path().join("run/ready.jsonl"),
        recording: None,
        data_dir: dir.path().join("data"),
    };
    Fixture { dir, config }
}

impl Fixture {
    /// A backend whose `mitmdump` is a shell script.
    fn stub(&self, script: &str, startup_timeout: Duration) -> Mitmdump {
        let program = self.dir.path().join("mitmdump");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        Mitmdump {
            program,
            startup_timeout,
        }
    }

    /// Shell that writes what the addon writes once it has loaded the policy.
    fn report_ready(&self) -> String {
        let hash = hex_sha256(&serde_json::to_vec(&self.config.policy).unwrap());
        format!(
            r#"echo '{{"event":"ready","policy_sha256":"{hash}","port":4321}}' >> '{}'"#,
            self.config.status_path.display()
        )
    }

    async fn start(&self, backend: &Mitmdump) -> Result<MitmdumpHandle, ProxyError> {
        loop {
            match backend.start(self.config.clone()).await {
                // Another test's fork can briefly hold the script open for writing.
                Err(ProxyError::Spawn(error))
                    if error.kind() == io::ErrorKind::ExecutableFileBusy => {}
                result => return result,
            }
        }
    }
}

fn is_running(pid: libc::pid_t) -> bool {
    // SAFETY: signal 0 only tests whether the process exists.
    unsafe { libc::kill(pid, 0) == 0 }
}

fn read_pid(path: &Path) -> libc::pid_t {
    fs::read_to_string(path).unwrap().trim().parse().unwrap()
}

const LONG: Duration = Duration::from_secs(20);

#[tokio::test]
async fn a_proxy_that_never_reports_ready_is_killed() {
    let fixture = fixture();
    let pid_file = fixture.dir.path().join("pid");
    let script = format!("echo $$ > '{}'; exec sleep 60", pid_file.display());
    let backend = fixture.stub(&script, Duration::from_secs(2));
    let error = fixture.start(&backend).await.unwrap_err();
    assert!(matches!(error, ProxyError::NotReady { .. }), "{error}");
    assert!(!is_running(read_pid(&pid_file)));
}

#[tokio::test]
async fn a_proxy_that_exits_is_reported() {
    let fixture = fixture();
    let backend = fixture.stub("exit 3", LONG);
    let error = fixture.start(&backend).await.unwrap_err();
    assert!(matches!(error, ProxyError::Exited { .. }), "{error}");
}

#[tokio::test]
async fn wait_exit_resolves_when_the_proxy_is_killed() {
    let fixture = fixture();
    let pid_file = fixture.dir.path().join("pid");
    let script = format!(
        "echo $$ > '{}'; {}; exec sleep 60",
        pid_file.display(),
        fixture.report_ready()
    );
    let backend = fixture.stub(&script, LONG);
    let mut handle = fixture.start(&backend).await.unwrap();
    assert_eq!(handle.listen_addr().port(), 4321);
    assert!(handle.ca_cert_path().ends_with("mitmproxy-ca-cert.pem"));

    // SAFETY: signals the stub started above.
    unsafe { libc::kill(read_pid(&pid_file), libc::SIGKILL) };
    let status = time::timeout(LONG, handle.wait_exit()).await.unwrap();
    assert!(status.contains("signal"), "{status}");
}

#[tokio::test]
async fn stop_kills_the_children_of_the_proxy_too() {
    let fixture = fixture();
    let pid_file = fixture.dir.path().join("pid");
    let script = format!(
        "sleep 60 & echo $! > '{}'; {}; wait",
        pid_file.display(),
        fixture.report_ready()
    );
    let backend = fixture.stub(&script, LONG);
    let handle = fixture.start(&backend).await.unwrap();
    let child = read_pid(&pid_file);
    handle.stop().await;
    // The orphan is reaped by init, which takes a moment.
    for _ in 0..100 {
        if !is_running(child) {
            return;
        }
        time::sleep(Duration::from_millis(50)).await;
    }
    panic!("child {child} survived");
}

/// An injector with one rule, for `api.test`, which answers `Bearer hunter2`.
async fn injector() -> Arc<Injector> {
    Arc::new(injector_for("Bearer ${{env:KEY}}").await)
}

async fn injector_for(value: &str) -> Injector {
    let text = format!(
        "version = 1\n[[allow]]\nhost = 'api.test'\n[[inject]]\nhost = 'api.test'\n\
         header = 'Authorization'\nvalue = '{value}'\n"
    );
    let policy = parse(&text).unwrap();
    let compiled = compile(&policy).unwrap();
    let variables = |_: &str| Some(OsString::from("hunter2"));
    Injector::prepare(&policy.inject, &compiled.inject, &variables)
        .await
        .unwrap()
}

/// A rule that allows every port of `host`.
fn rule(host: &str) -> CompiledRule {
    let text = format!("version = 1\n[[allow]]\nhost = '{host}'\n");
    compile(&parse(&text).unwrap()).unwrap().allow.remove(0)
}

/// The reply to asking for the value of the rule of `injector()`.
async fn ask(socket: &Path) -> String {
    let mut stream = UnixStream::connect(socket).await.unwrap();
    let request = "{\"host\":\"api.test\",\"header\":\"Authorization\"}\n";
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).await.unwrap();
    line
}

#[tokio::test]
async fn secrets_are_only_served_on_a_private_socket() {
    let mut fixture = fixture();
    fixture.config.injector = Some(injector().await);
    let args = fixture.dir.path().join("args");
    let script = format!(
        "printf '%s\\n' \"$@\" > '{}'; env >> '{}'; {}; exec sleep 60",
        args.display(),
        args.display(),
        fixture.report_ready()
    );
    let backend = fixture.stub(&script, LONG);
    let handle = fixture.start(&backend).await.unwrap();
    let args = fs::read_to_string(args).unwrap();
    let run_dir = fixture.config.status_path.parent().unwrap();
    let socket = run_dir.join("secrets.sock");
    assert!(args.contains(&format!("sour_secrets={}", socket.display())));
    assert!(!args.contains("hunter2"));
    assert_eq!(
        fs::metadata(&socket).unwrap().permissions().mode() & 0o777,
        0o600
    );

    assert_eq!(ask(&socket).await, "{\"value\":\"Bearer hunter2\"}\n");

    for entry in fs::read_dir(run_dir).unwrap() {
        let path = entry.unwrap().path();
        if path != socket {
            let contents = fs::read(&path).unwrap();
            assert!(!String::from_utf8_lossy(&contents).contains("hunter2"));
        }
    }
    handle.stop().await;
}

#[tokio::test]
async fn a_reload_rewrites_the_policy_and_swaps_the_values() {
    let mut fixture = fixture();
    fixture.config.injector = Some(injector().await);
    let script = format!("{}; exec sleep 60", fixture.report_ready());
    let backend = fixture.stub(&script, LONG);
    let handle = fixture.start(&backend).await.unwrap();
    let reloader = handle.reloader();

    let mut policy = fixture.config.policy.clone();
    policy.allow = vec![rule("b.test")];
    let injector = Arc::new(injector_for("Bearer ${{env:KEY}}-2").await);
    reloader.apply(&policy, injector).unwrap();

    let file = fixture
        .config
        .status_path
        .with_file_name("policy.compiled.json");
    let written: CompiledPolicy = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(written, policy);
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let socket = fixture.config.status_path.with_file_name("secrets.sock");
    assert_eq!(ask(&socket).await, "{\"value\":\"Bearer hunter2-2\"}\n");
    handle.stop().await;
}

#[tokio::test]
async fn a_reload_that_needs_values_without_a_way_to_ask_is_refused() {
    let fixture = fixture();
    let script = format!("{}; exec sleep 60", fixture.report_ready());
    let backend = fixture.stub(&script, LONG);
    let handle = fixture.start(&backend).await.unwrap();
    let mut policy = fixture.config.policy.clone();
    policy.inject = vec![CompiledInjection {
        host: "api.test".to_owned(),
        header: "Authorization".to_owned(),
    }];
    let error = handle
        .reloader()
        .apply(&policy, injector().await)
        .unwrap_err();
    assert!(matches!(error, ProxyError::Reload(_)), "{error}");
    handle.stop().await;
}

#[tokio::test]
async fn the_socket_goes_when_the_proxy_does() {
    let mut fixture = fixture();
    fixture.config.injector = Some(injector().await);
    let script = format!("{}; exec sleep 60", fixture.report_ready());
    let backend = fixture.stub(&script, LONG);
    let handle = fixture.start(&backend).await.unwrap();
    let socket = fixture.config.status_path.with_file_name("secrets.sock");
    assert!(socket.exists());
    drop(handle);
    assert!(!socket.exists());
}

#[tokio::test]
async fn the_data_directory_is_private() {
    let fixture = fixture();
    let backend = fixture.stub("exit 1", LONG);
    fixture.start(&backend).await.unwrap_err();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&fixture.config.data_dir), 0o700);
    assert_eq!(mode(&fixture.config.data_dir.join("mitmproxy")), 0o700);

    let open = fs::Permissions::from_mode(0o755);
    fs::set_permissions(&fixture.config.data_dir, open).unwrap();
    let error = fixture.start(&backend).await.unwrap_err();
    assert!(matches!(error, ProxyError::Insecure(_)), "{error}");
}

#[tokio::test]
async fn refuses_a_config_file_and_a_public_address() {
    let mut fixture = fixture();
    let backend = fixture.stub("exit 1", LONG);
    fixture.start(&backend).await.unwrap_err();
    let config = fixture.config.data_dir.join("mitmproxy/config.yaml");
    fs::write(config, "ignore_hosts: ['.*']").unwrap();
    let error = fixture.start(&backend).await.unwrap_err();
    assert!(matches!(error, ProxyError::UnexpectedConfig(_)), "{error}");

    fixture.config.listen = "0.0.0.0:0".parse().unwrap();
    let error = fixture.start(&backend).await.unwrap_err();
    assert!(matches!(error, ProxyError::NotLoopback(_)), "{error}");
}

/// Run by hand with `cargo test real_mitmdump -- --ignored`.
#[tokio::test]
#[ignore = "needs mitmdump"]
async fn real_mitmdump_reports_ready_with_the_embedded_addon() {
    let mut fixture = fixture();
    // The addon refuses to start unless it is told where to ask for the values.
    fixture.config.policy.inject = vec![CompiledInjection {
        host: "api.test".to_owned(),
        header: "Authorization".to_owned(),
    }];
    fixture.config.injector = Some(injector().await);
    let mut handle = Mitmdump::default()
        .start(fixture.config.clone())
        .await
        .unwrap();
    assert!(handle.ca_cert_path().is_file());
    std::net::TcpStream::connect(handle.listen_addr()).unwrap();
    let running = time::timeout(Duration::from_secs(3), handle.wait_exit()).await;
    assert!(running.is_err(), "{running:?}");
    let address = handle.listen_addr();
    handle.stop().await;
    assert!(std::net::TcpStream::connect(address).is_err());
}
