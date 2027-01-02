use std::ffi::OsString;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

use super::*;
use crate::feature::policy::{compile, parse};

async fn injector() -> Arc<Injector> {
    let text = "version = 1\n[[allow]]\nhost = 'a.com'\n[[inject]]\nhost = 'a.com'\n\
                header = 'X-Key'\nvalue = 'Bearer ${{env:KEY}}'\n";
    let policy = parse(text).unwrap();
    let compiled = compile(&policy).unwrap().inject;
    let variables = |_: &str| Some(OsString::from("hunter2"));
    Arc::new(
        Injector::prepare(&policy.inject, &compiled, &variables)
            .await
            .unwrap(),
    )
}

async fn ask(path: &Path, request: &str) -> String {
    let mut stream = BufReader::new(UnixStream::connect(path).await.unwrap());
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut line = String::new();
    stream.read_line(&mut line).await.unwrap();
    line
}

#[tokio::test]
async fn answers_with_a_value_or_an_error_that_holds_none() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("secrets.sock");
    let server = SecretServer::bind(&path, injector().await).unwrap();
    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    let found = ask(&path, "{\"host\":\"a.com\",\"header\":\"x-key\"}\n").await;
    assert_eq!(found, "{\"value\":\"Bearer hunter2\"}\n");
    let unknown = ask(&path, "{\"host\":\"b.com\",\"header\":\"x-key\"}\n").await;
    assert!(
        unknown.starts_with("{\"error\":\"cannot inject: no rule"),
        "{unknown}"
    );
    let garbled = ask(&path, "hunter2\n").await;
    assert!(garbled.starts_with("{\"error\""), "{garbled}");
    assert!(!garbled.contains("hunter2"));

    drop(server);
    assert!(!path.exists());
}
