use std::path::Path;

use sqlx::sqlite::SqliteConnectOptions;
use sqlx::{Connection, SqliteConnection};
use tokio::runtime::Runtime;

use super::*;
use crate::feature::request_log::{RequestLog, RunKind, RunRecord, db_path};

const RUNS: [(&str, &str, &str, &str); 2] = [
    ("1-a", "run", "base", "2026-12-01T10:00:00.000Z"),
    ("2-b", "run", "dev", "2026-12-02T10:00:00.000Z"),
];

/// `(run, ts, event, method, host, path, status, reason)`
type Seed = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Option<i64>,
    Option<&'static str>,
);

const REQUESTS: [Seed; 7] = [
    (
        "1-a",
        "2026-12-01T10:00:01Z",
        "allow",
        "CONNECT",
        "api.github.com",
        "",
        None,
        None,
    ),
    (
        "1-a",
        "2026-12-01T10:00:01Z",
        "allow",
        "GET",
        "api.github.com",
        "/repos/a",
        Some(200),
        None,
    ),
    (
        "1-a",
        "2026-12-01T10:00:02Z",
        "deny",
        "CONNECT",
        "evil.test",
        "",
        None,
        Some("not in policy"),
    ),
    (
        "1-a",
        "2026-12-01T10:00:03Z",
        "deny",
        "GET",
        "evil.test",
        "/x/info/refs",
        Some(403),
        Some("not in policy"),
    ),
    (
        "2-b",
        "2026-12-02T10:00:04Z",
        "deny",
        "GET",
        "evil.test",
        "/x/info/refs",
        Some(403),
        Some("not in policy"),
    ),
    (
        "2-b",
        "2026-12-02T10:00:05Z",
        "deny",
        "GET",
        "a.evil.test",
        "/y\u{1b}[2J",
        Some(403),
        Some("not in policy"),
    ),
    (
        "2-b",
        "2026-12-02T10:00:06Z",
        "deny",
        "CONNECT",
        "pinned.test",
        "",
        Some(403),
        Some("denied by policy"),
    ),
];

fn seeded() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new().unwrap();
    runtime.block_on(seed(dir.path()));
    dir
}

async fn seed(data_dir: &Path) {
    let log = RequestLog::open(data_dir).await.unwrap();
    for (id, _, image, _) in RUNS {
        let record = RunRecord {
            run_id: id.to_owned(),
            kind: RunKind::Run,
            image: image.to_owned(),
            policy: "p.toml".to_owned(),
        };
        log.start_run(&record).await.unwrap();
    }
    log.set_saved_to("2-b", "saved").await.unwrap();
    drop(log);
    let options = SqliteConnectOptions::new().filename(db_path(data_dir));
    let mut db = SqliteConnection::connect_with(&options).await.unwrap();
    for (id, _, _, started) in RUNS {
        sqlx::query("UPDATE runs SET started_at = ? WHERE run_id = ?")
            .bind(started)
            .bind(id)
            .execute(&mut db)
            .await
            .unwrap();
    }
    for (run, ts, event, method, host, path, status, reason) in REQUESTS {
        sqlx::query(
            "INSERT INTO requests (run_id, ts, event, method, host, port, path, status, reason)
             VALUES (?, ?, ?, ?, ?, 443, ?, ?, ?)",
        )
        .bind(run)
        .bind(ts)
        .bind(event)
        .bind(method)
        .bind(host)
        .bind(path)
        .bind(status)
        .bind(reason)
        .execute(&mut db)
        .await
        .unwrap();
    }
}

fn hosts(page: &Page<SummaryRow>) -> Vec<(String, String, i64)> {
    let row = |row: &SummaryRow| {
        let host = row.host.clone().unwrap_or_default();
        (host, row.path.clone().unwrap_or_default(), row.count)
    };
    page.rows.iter().map(row).collect()
}

#[test]
fn a_missing_database_is_an_empty_result() {
    let dir = tempfile::tempdir().unwrap();
    let page = summary(dir.path(), &Filter::default(), 10).unwrap();
    assert_eq!((page.rows.len(), page.truncated), (0, false));
    assert!(
        runs(dir.path(), &Filter::default(), 10)
            .unwrap()
            .rows
            .is_empty()
    );
    assert!(
        search(dir.path(), &Filter::default(), 10)
            .unwrap()
            .rows
            .is_empty()
    );
}

#[test]
fn runs_list_newest_first_with_their_request_counts() {
    let dir = seeded();
    let page = runs(dir.path(), &Filter::default(), 10).unwrap();
    let ids: Vec<_> = page.rows.iter().map(|run| run.run_id.as_str()).collect();
    assert_eq!(ids, ["2-b", "1-a"]);
    assert_eq!(page.rows[0].requests, 3);
    assert_eq!(page.rows[0].ended_at, None);
}

#[test]
fn the_image_filter_matches_the_saved_image_too() {
    let dir = seeded();
    for image in ["dev", "saved"] {
        let filter = Filter {
            image: Some(image.to_owned()),
            ..Filter::default()
        };
        let page = runs(dir.path(), &filter, 10).unwrap();
        assert_eq!(page.rows.len(), 1, "{image}");
    }
}

#[test]
fn a_run_is_found_by_its_vm_name() {
    let dir = seeded();
    let filter = Filter {
        run: Some("sour-run-1-a".to_owned()),
        ..Filter::default()
    };
    assert_eq!(search(dir.path(), &filter, 10).unwrap().rows.len(), 2);
}

#[test]
fn a_summary_counts_a_request_once() {
    let dir = seeded();
    let page = summary(dir.path(), &Filter::default(), 10).unwrap();
    let github = hosts(&page)
        .into_iter()
        .filter(|(host, ..)| host == "api.github.com")
        .collect::<Vec<_>>();
    assert_eq!(
        github,
        [("api.github.com".to_owned(), "/repos/a".to_owned(), 1)]
    );
    assert_eq!(
        hosts(&page)[0],
        ("evil.test".to_owned(), "/x/info/refs".to_owned(), 2)
    );
}

#[test]
fn connects_can_be_asked_for() {
    let dir = seeded();
    let filter = Filter {
        connects: true,
        host: Some("api.github.com".to_owned()),
        ..Filter::default()
    };
    assert_eq!(search(dir.path(), &filter, 10).unwrap().rows.len(), 2);
}

#[test]
fn outcomes_split_allowed_from_denied() {
    let dir = seeded();
    let allowed = Filter {
        outcome: Some(Outcome::Allowed),
        ..Filter::default()
    };
    assert_eq!(search(dir.path(), &allowed, 10).unwrap().rows.len(), 1);
    let denied = Filter {
        outcome: Some(Outcome::Denied),
        ..Filter::default()
    };
    // The recorded tunnel's CONNECT is hidden; the refused CONNECT with a status is not.
    assert_eq!(search(dir.path(), &denied, 10).unwrap().rows.len(), 4);
}

#[test]
fn hosts_match_exactly_or_by_subdomain() {
    let dir = seeded();
    let count = |host: &str| {
        let filter = Filter {
            host: Some(host.to_owned()),
            ..Filter::default()
        };
        search(dir.path(), &filter, 10).unwrap().rows.len()
    };
    assert_eq!(count("evil.test"), 2);
    assert_eq!(count("EVIL.test"), 2);
    assert_eq!(count("*.evil.test"), 1);
    assert_eq!(count("*.test"), 4);
}

#[test]
fn paths_match_exactly_or_by_prefix() {
    let dir = seeded();
    let count = |path: &str| {
        let filter = Filter {
            path: Some(path.to_owned()),
            ..Filter::default()
        };
        search(dir.path(), &filter, 10).unwrap().rows.len()
    };
    assert_eq!(count("/x/info/refs"), 2);
    assert_eq!(count("/x"), 0);
    assert_eq!(count("/x/*"), 2);
    assert_eq!(count("/%/*"), 0);
}

#[test]
fn filters_are_values_and_never_sql() {
    let dir = seeded();
    let filter = Filter {
        host: Some("x' OR '1'='1".to_owned()),
        ..Filter::default()
    };
    assert!(search(dir.path(), &filter, 10).unwrap().rows.is_empty());
}

#[test]
fn time_bounds_pick_a_window() {
    let dir = seeded();
    let filter = Filter {
        since: Some("2026-12-02".to_owned()),
        until: Some("2026-12-03".to_owned()),
        ..Filter::default()
    };
    assert_eq!(search(dir.path(), &filter, 10).unwrap().rows.len(), 3);
}

#[test]
fn output_is_bounded_and_says_so() {
    let dir = seeded();
    let page = search(dir.path(), &Filter::default(), 2).unwrap();
    assert_eq!((page.rows.len(), page.truncated), (2, true));
    assert!(render::truncation(&page).is_some());
    let all = search(dir.path(), &Filter::default(), 50).unwrap();
    assert!(!all.truncated && render::truncation(&all).is_none());
}

#[test]
fn text_output_escapes_what_the_guest_sent() {
    let dir = seeded();
    let page = search(dir.path(), &Filter::default(), 50).unwrap();
    let text = render::search(&page);
    assert!(!text.contains('\u{1b}'));
    assert!(text.contains("/y\\u{1b}[2J"));
    assert_eq!(render::escape("a\nb\\"), "a\\nb\\\\");
}

#[test]
fn an_unknown_schema_version_is_an_error() {
    let dir = seeded();
    let runtime = Runtime::new().unwrap();
    runtime.block_on(async {
        let options = SqliteConnectOptions::new().filename(db_path(dir.path()));
        let mut db = SqliteConnection::connect_with(&options).await.unwrap();
        sqlx::query("PRAGMA user_version = 99")
            .execute(&mut db)
            .await
            .unwrap();
    });
    let error = summary(dir.path(), &Filter::default(), 10).unwrap_err();
    assert!(matches!(error, LogsError::Version(99)));
}

#[test]
fn json_has_the_rows_and_whether_they_were_cut() {
    let dir = seeded();
    let page = runs(dir.path(), &Filter::default(), 1).unwrap();
    let value: serde_json::Value = serde_json::from_str(&render::json(&page)).unwrap();
    assert_eq!(value["truncated"], true);
    assert_eq!(value["rows"][0]["run_id"], "2-b");
}
