use std::ffi::OsString;
use std::net::SocketAddr;
use std::path::Path;

use crate::feature::proxy::mitmdump::files::RunFiles;

/// The full argument list. Nothing here comes from the user's options, and nothing may relax
/// enforcement (`--ignore-hosts`, `--allow-hosts`, `--tcp-hosts`, `--ssl-insecure`).
pub(super) fn build(listen: SocketAddr, files: &RunFiles) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "--listen-host".into(),
        listen.ip().to_string().into(),
        "--listen-port".into(),
        listen.port().to_string().into(),
        "--scripts".into(),
        files.addon.clone().into(),
    ];
    let mut options: Vec<OsString> = vec![
        path_option("confdir", &files.config_dir),
        path_option("sour_policy", &files.policy),
        path_option("sour_status", &files.log),
        "stream_large_bodies=1m".into(),
        // Do not contact a server before the addon has allowed the request.
        "connection_strategy=lazy".into(),
        "rawtcp=false".into(),
        // The built-in certificate download site would answer whatever the policy says.
        "onboarding=false".into(),
        // Keeps request URLs, which can carry secrets, out of the captured output.
        "flow_detail=0".into(),
    ];
    if let Some(secrets) = &files.secrets {
        options.push(path_option("sour_secrets", secrets));
    }
    if let Some(recording) = &files.recording {
        options.push(path_option("sour_db", &recording.db_path));
        options.push(format!("sour_run={}", recording.run_id).into());
    }
    for option in options {
        args.push("--set".into());
        args.push(option);
    }
    args
}

fn path_option(name: &str, value: &Path) -> OsString {
    let mut option = OsString::from(name);
    option.push("=");
    option.push(value);
    option
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feature::proxy::Recording;

    fn files() -> RunFiles {
        RunFiles {
            config_dir: "/data/mitmproxy".into(),
            addon: "/run/sour_policy.py".into(),
            policy: "/run/policy.compiled.json".into(),
            secrets: None,
            log: "/run/ready.jsonl".into(),
            output: "/run/mitmdump.log".into(),
            recording: None,
            policy_hash: String::new(),
        }
    }

    #[test]
    fn a_recording_adds_the_database_and_the_run() {
        let mut files = files();
        files.recording = Some(Recording {
            db_path: "/data/requests.db".into(),
            run_id: "12-ab".into(),
        });
        let args = build("127.0.0.1:0".parse().unwrap(), &files);
        assert!(args.contains(&OsString::from("sour_db=/data/requests.db")));
        assert!(args.contains(&OsString::from("sour_run=12-ab")));
    }

    #[test]
    fn the_secret_socket_is_an_option_and_no_value_is_an_argument() {
        let mut files = files();
        files.secrets = Some("/run/secrets.sock".into());
        let args = build("127.0.0.1:0".parse().unwrap(), &files);
        assert!(args.contains(&OsString::from("sour_secrets=/run/secrets.sock")));
    }

    #[test]
    fn exact_argument_list() {
        let args = build("127.0.0.1:0".parse().unwrap(), &files());
        let expected = [
            "--listen-host",
            "127.0.0.1",
            "--listen-port",
            "0",
            "--scripts",
            "/run/sour_policy.py",
            "--set",
            "confdir=/data/mitmproxy",
            "--set",
            "sour_policy=/run/policy.compiled.json",
            "--set",
            "sour_status=/run/ready.jsonl",
            "--set",
            "stream_large_bodies=1m",
            "--set",
            "connection_strategy=lazy",
            "--set",
            "rawtcp=false",
            "--set",
            "onboarding=false",
            "--set",
            "flow_detail=0",
        ];
        assert_eq!(args, expected);
    }
}
