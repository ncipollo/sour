use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::sync::Arc;

use super::*;
use crate::feature::policy::{compile, parse};

fn variables(name: &str) -> Option<OsString> {
    match name {
        "KEY" => Some("hunter2".into()),
        "EMPTY" => Some("".into()),
        "LINES" => Some("hunter2\r\nHost: evil.test".into()),
        _ => None,
    }
}

/// One rule for each value, for the headers `X-Key0`, `X-Key1` and so on of `a.com`.
fn policy(values: &[&str]) -> (Vec<Injection>, Vec<CompiledInjection>) {
    let mut text = "version = 1\n[[allow]]\nhost = 'a.com'\n".to_owned();
    for (i, value) in values.iter().enumerate() {
        text +=
            &format!("[[inject]]\nhost = 'a.com'\nheader = 'X-Key{i}'\nvalue = '''{value}'''\n");
    }
    let policy = parse(&text).unwrap();
    let compiled = compile(&policy).unwrap().inject;
    (policy.inject, compiled)
}

async fn prepare(values: &[&str]) -> Result<Injector, SecretError> {
    let (injections, compiled) = policy(values);
    Injector::prepare(&injections, &compiled, &variables).await
}

async fn values(values: &[&str]) -> Result<Vec<String>, SecretError> {
    let injector = prepare(values).await?;
    let mut found = Vec::new();
    for i in 0..values.len() {
        let secret = injector.value("a.com", &format!("x-key{i}")).await?;
        found.push(secret.expose().to_owned());
    }
    Ok(found)
}

/// A command that adds a line to a file each time it runs, then prints `key<lines so far>`.
fn counting(dir: &Path) -> String {
    let count = dir.join("count");
    format!(
        "${{{{cmd:echo x >> '{0}'; echo key$(wc -l < '{0}' | tr -d ' ')}}}}",
        count.display()
    )
}

fn runs(dir: &Path) -> usize {
    fs::read_to_string(dir.join("count")).map_or(0, |text| text.lines().count())
}

#[tokio::test]
async fn fills_in_variables_and_command_output() {
    let resolved = values(&[
        "Bearer ${{env:KEY}}",
        "${{cmd:printf 'a b\\n\\n'}}/${{env:KEY}}",
    ])
    .await
    .unwrap();
    assert_eq!(resolved, ["Bearer hunter2", "a b/hunter2"]);
}

#[tokio::test]
async fn fails_without_quoting_anything_secret() {
    let cases = [
        ("${{env:MISSING}}", "MISSING is not set"),
        ("${{env:EMPTY}}", "EMPTY gave an empty value"),
        ("${{env:LINES}}", "LINES gave a value that is not one line"),
        ("${{cmd:echo hunter2; exit 3}}", "failed (exit status: 3)"),
        ("${{cmd:true}}", "gave an empty value"),
        ("${{cmd:printf 'hunter2\\nhunter2'}}", "not one line"),
        ("${{cmd:printf '\\377'}}", "not one line"),
    ];
    for (value, expected) in cases {
        let message = values(&[value]).await.unwrap_err().to_string();
        assert!(message.contains(expected), "{value}: {message}");
        assert!(!message.contains("hunter2"), "{message}");
    }
}

#[tokio::test]
async fn a_command_shared_by_rules_runs_once_at_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let value = counting(dir.path());
    let injector = prepare(&[&value, &value]).await.unwrap();
    assert_eq!(runs(dir.path()), 1);
    let first = injector.value("a.com", "X-Key0").await.unwrap();
    let second = injector.value("a.com", "x-key1").await.unwrap();
    assert_eq!(first, second);
    assert_eq!(first.expose(), "key1");
    assert_eq!(runs(dir.path()), 1);
}

#[tokio::test]
async fn a_command_runs_again_once_its_output_is_old() {
    let dir = tempfile::tempdir().unwrap();
    let value = counting(dir.path());
    let (injections, compiled) = policy(&[&value]);
    let injector = Injector::prepare(&injections, &compiled, &variables)
        .await
        .unwrap()
        .timing(Duration::ZERO, COMMAND_TIMEOUT);
    assert_eq!(
        injector.value("a.com", "x-key0").await.unwrap().expose(),
        "key2"
    );
    assert_eq!(
        injector.value("a.com", "x-key0").await.unwrap().expose(),
        "key3"
    );
}

#[tokio::test]
async fn requests_at_the_same_time_share_one_run() {
    let dir = tempfile::tempdir().unwrap();
    let count = dir.path().join("count");
    let value = format!(
        "${{{{cmd:echo x >> '{}'; sleep 0.3; echo key}}}}",
        count.display()
    );
    let (injections, compiled) = policy(&[&value]);
    let injector = Injector::prepare(&injections, &compiled, &variables)
        .await
        .unwrap();
    // The start's run is old enough to be replaced, so the next callers have to run it.
    let injector = Arc::new(injector.timing(Duration::from_millis(100), COMMAND_TIMEOUT));
    tokio::time::sleep(Duration::from_millis(150)).await;
    let calls: Vec<_> = (0..5)
        .map(|_| {
            let injector = Arc::clone(&injector);
            tokio::spawn(async move { injector.value("a.com", "x-key0").await })
        })
        .collect();
    for call in calls {
        assert_eq!(call.await.unwrap().unwrap().expose(), "key");
    }
    // One at the start, one for all the callers.
    assert_eq!(runs(dir.path()), 2);
}

#[tokio::test]
async fn a_refreshed_token_is_used_and_a_failure_is_never_papered_over() {
    let dir = tempfile::tempdir().unwrap();
    let token = dir.path().join("token");
    fs::write(&token, "old").unwrap();
    let value = format!("${{{{cmd:cat '{}'}}}}", token.display());
    let (injections, compiled) = policy(&[&value]);
    let injector = Injector::prepare(&injections, &compiled, &variables)
        .await
        .unwrap()
        .timing(Duration::ZERO, COMMAND_TIMEOUT);
    assert_eq!(
        injector.value("a.com", "x-key0").await.unwrap().expose(),
        "old"
    );
    fs::write(&token, "new").unwrap();
    assert_eq!(
        injector.value("a.com", "x-key0").await.unwrap().expose(),
        "new"
    );
    fs::remove_file(&token).unwrap();
    let error = injector.value("a.com", "x-key0").await.unwrap_err();
    assert!(error.to_string().contains("failed"), "{error}");
}

#[tokio::test]
async fn a_hanging_command_times_out() {
    let (injections, compiled) = policy(&["${{cmd:[ -e /nonexistent-sour ] || true; echo key}}"]);
    let injector = Injector::prepare(&injections, &compiled, &variables)
        .await
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let flag = dir.path().join("flag");
    let hang = format!(
        "${{{{cmd:[ -e '{0}' ] && sleep 30; echo key}}}}",
        flag.display()
    );
    let (injections, compiled) = policy(&[&hang]);
    let hanging = Injector::prepare(&injections, &compiled, &variables)
        .await
        .unwrap()
        .timing(Duration::ZERO, Duration::from_millis(200));
    fs::write(&flag, "").unwrap();
    let error = hanging.value("a.com", "x-key0").await.unwrap_err();
    assert!(
        error.to_string().contains("did not finish in time"),
        "{error}"
    );
    assert_eq!(
        injector.value("a.com", "x-key0").await.unwrap().expose(),
        "key"
    );
}

#[tokio::test]
async fn an_unknown_header_is_refused() {
    let injector = prepare(&["${{env:KEY}}"]).await.unwrap();
    for (host, header) in [("b.com", "X-Key0"), ("a.com", "X-Other")] {
        let error = injector.value(host, header).await.unwrap_err();
        assert!(matches!(error, SecretError::NoRule { .. }), "{error}");
    }
}

#[tokio::test]
async fn debug_output_shows_no_values() {
    let injector = prepare(&["${{env:KEY}}"]).await.unwrap();
    assert!(!format!("{injector:?}").contains("hunter2"));
}
