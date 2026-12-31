use std::fs;
use std::os::unix::fs::PermissionsExt;

use sqlx::Row;

use super::*;

fn record() -> RunRecord {
    RunRecord {
        run_id: "123-abc".to_owned(),
        kind: RunKind::Run,
        image: "base".to_owned(),
        policy: "policy.toml".to_owned(),
    }
}

#[tokio::test]
async fn a_run_is_recorded_from_start_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let log = RequestLog::open(dir.path()).await.unwrap();
    log.start_run(&record()).await.unwrap();
    let row = sqlx::query("SELECT ended_at, saved_to FROM runs")
        .fetch_one(&log.pool)
        .await
        .unwrap();
    assert_eq!(row.get::<Option<String>, _>("ended_at"), None);
    log.set_saved_to("123-abc", "next").await.unwrap();
    log.end_run("123-abc").await.unwrap();
    let row = sqlx::query("SELECT ended_at, saved_to FROM runs")
        .fetch_one(&log.pool)
        .await
        .unwrap();
    assert!(row.get::<Option<String>, _>("ended_at").is_some());
    assert_eq!(row.get::<String, _>("saved_to"), "next");
}

#[tokio::test]
async fn the_database_is_private_and_versioned() {
    let dir = tempfile::tempdir().unwrap();
    let log = RequestLog::open(dir.path()).await.unwrap();
    let mode = fs::metadata(db_path(dir.path()))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&log.pool)
        .await
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

#[tokio::test]
async fn opening_twice_keeps_what_was_recorded() {
    let dir = tempfile::tempdir().unwrap();
    let log = RequestLog::open(dir.path()).await.unwrap();
    log.start_run(&record()).await.unwrap();
    drop(log);
    let log = RequestLog::open(dir.path()).await.unwrap();
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM runs")
        .fetch_one(&log.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}
