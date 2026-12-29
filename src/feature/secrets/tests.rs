use std::fs;

use super::*;
use crate::feature::policy::parse;

fn injections(values: &[&str]) -> Vec<Injection> {
    let mut text = "version = 1\n".to_owned();
    for value in values {
        text += &format!("[[inject]]\nhost = 'a.com'\nheader = 'X-Key'\nvalue = '''{value}'''\n");
    }
    parse(&text).unwrap().inject
}

fn variables(name: &str) -> Option<OsString> {
    match name {
        "KEY" => Some("hunter2".into()),
        "EMPTY" => Some("".into()),
        "LINES" => Some("hunter2\r\nHost: evil.test".into()),
        _ => None,
    }
}

async fn values(values: &[&str]) -> Result<Vec<String>, SecretError> {
    let secrets = resolve(&injections(values), &variables).await?;
    Ok(secrets.iter().map(|s| s.expose().to_owned()).collect())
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
async fn runs_each_command_once() {
    let dir = tempfile::tempdir().unwrap();
    let count = dir.path().join("count");
    let value = format!("${{{{cmd:echo x >> '{}'; echo key}}}}", count.display());
    assert_eq!(values(&[&value, &value]).await.unwrap(), ["key", "key"]);
    assert_eq!(fs::read_to_string(count).unwrap(), "x\n");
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

#[test]
fn debug_output_is_redacted() {
    let debug = format!("{:?}", Secret::new("hunter2".to_owned()));
    assert!(!debug.contains("hunter2"), "{debug}");
}
