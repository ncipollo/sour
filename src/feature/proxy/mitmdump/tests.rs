use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use tempfile::TempDir;

use super::files::hex_sha256;
use super::*;
use crate::feature::policy::{CompiledInjection, CompiledPolicy};
use crate::feature::secrets::Secret;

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
        injected: Vec::new(),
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

#[tokio::test]
async fn secrets_are_only_on_standard_input() {
    let mut fixture = fixture();
    fixture.config.injected = vec![Secret::new("Bearer hunter2".to_owned())];
    let input = fixture.dir.path().join("input");
    let args = fixture.dir.path().join("args");
    let script = format!(
        "cat > '{}'; printf '%s\\n' \"$@\" > '{}'; env >> '{}'; {}; exec sleep 60",
        input.display(),
        args.display(),
        args.display(),
        fixture.report_ready()
    );
    let backend = fixture.stub(&script, LONG);
    let handle = fixture.start(&backend).await.unwrap();
    assert_eq!(fs::read_to_string(input).unwrap(), r#"["Bearer hunter2"]"#);
    assert!(!fs::read_to_string(args).unwrap().contains("hunter2"));
    let run_dir = fixture.config.status_path.parent().unwrap();
    for entry in fs::read_dir(run_dir).unwrap() {
        let contents = fs::read(entry.unwrap().path()).unwrap();
        assert!(!String::from_utf8_lossy(&contents).contains("hunter2"));
    }
    handle.stop().await;
}

#[tokio::test]
async fn a_proxy_that_never_reads_its_input_still_times_out() {
    let mut fixture = fixture();
    // Larger than a pipe buffer.
    fixture.config.injected = vec![Secret::new("x".repeat(1 << 20))];
    let backend = fixture.stub("exec sleep 60", Duration::from_secs(2));
    let error = fixture.start(&backend).await.unwrap_err();
    assert!(matches!(error, ProxyError::NotReady { .. }), "{error}");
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
    // The addon refuses to start unless the value arrives on its standard input.
    fixture.config.policy.inject = vec![CompiledInjection {
        host: "example.com".to_owned(),
        header: "Authorization".to_owned(),
    }];
    fixture.config.injected = vec![Secret::new("Bearer test".to_owned())];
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
