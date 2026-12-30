use std::path::PathBuf;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};
use sqlx::{QueryBuilder, Row, Sqlite};

use crate::feature::logs::{Filter, LogsError, Page, RequestRow, RunRow, SummaryRow};
use crate::feature::request_log::SCHEMA_VERSION;

fn query_error(error: impl std::fmt::Display) -> LogsError {
    LogsError::Query(error.to_string())
}

/// Opens the database for reading, without creating it. `None` when there is none, which is no
/// results rather than an error.
async fn open(path: PathBuf) -> Result<Option<SqlitePool>, LogsError> {
    if !path.exists() {
        return Ok(None);
    }
    let options = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .busy_timeout(std::time::Duration::from_secs(5));
    let pool = SqlitePool::connect_with(options)
        .await
        .map_err(query_error)?;
    let version: i64 = sqlx::query_scalar("PRAGMA user_version")
        .fetch_one(&pool)
        .await
        .map_err(query_error)?;
    // A file that sour has made but not yet migrated has no version, and no rows.
    match version {
        0 => Ok(None),
        SCHEMA_VERSION => Ok(Some(pool)),
        other => Err(LogsError::Version(other)),
    }
}

fn page<T>(mut rows: Vec<T>, limit: u32) -> Page<T> {
    let truncated = rows.len() > limit as usize;
    rows.truncate(limit as usize);
    Page {
        limit,
        truncated,
        rows,
    }
}

fn limited(sql: &mut QueryBuilder<Sqlite>, limit: u32) {
    // One more than asked for, to know that the output was cut.
    sql.push(" LIMIT ").push_bind(i64::from(limit) + 1);
}

pub(super) async fn runs(
    path: PathBuf,
    filter: &Filter,
    limit: u32,
) -> Result<Page<RunRow>, LogsError> {
    let Some(pool) = open(path).await? else {
        return Ok(page(Vec::new(), limit));
    };
    let mut sql = QueryBuilder::new(
        "SELECT r.run_id, r.kind, r.image, r.saved_to, r.policy, r.started_at, r.ended_at,
                (SELECT COUNT(*) FROM requests q WHERE q.run_id = r.run_id) AS requests
         FROM runs r",
    );
    filter.push_runs(&mut sql);
    sql.push(" ORDER BY r.started_at DESC, r.run_id");
    limited(&mut sql, limit);
    let rows = sql.build().fetch_all(&pool).await.map_err(query_error)?;
    let rows = rows.iter().map(run_row).collect();
    Ok(page(rows, limit))
}

fn run_row(row: &sqlx::sqlite::SqliteRow) -> RunRow {
    RunRow {
        run_id: row.get("run_id"),
        kind: row.get("kind"),
        image: row.get("image"),
        saved_to: row.get("saved_to"),
        policy: row.get("policy"),
        started_at: row.get("started_at"),
        ended_at: row.get("ended_at"),
        requests: row.get("requests"),
    }
}

pub(super) async fn summary(
    path: PathBuf,
    filter: &Filter,
    limit: u32,
) -> Result<Page<SummaryRow>, LogsError> {
    let Some(pool) = open(path).await? else {
        return Ok(page(Vec::new(), limit));
    };
    let mut sql = QueryBuilder::new(
        "SELECT q.host, q.port, q.method, q.path, q.event, q.reason, COUNT(*) AS count,
                MIN(q.ts) AS first_seen, MAX(q.ts) AS last_seen
         FROM requests q JOIN runs r ON r.run_id = q.run_id",
    );
    filter.push_requests(&mut sql);
    sql.push(
        " GROUP BY q.host, q.port, q.method, q.path, q.event, q.reason
          ORDER BY count DESC, q.host, q.path",
    );
    limited(&mut sql, limit);
    let rows = sql.build().fetch_all(&pool).await.map_err(query_error)?;
    let rows = rows
        .iter()
        .map(|row| SummaryRow {
            host: row.get("host"),
            port: row.get("port"),
            method: row.get("method"),
            path: row.get("path"),
            event: row.get("event"),
            reason: row.get("reason"),
            count: row.get("count"),
            first_seen: row.get("first_seen"),
            last_seen: row.get("last_seen"),
        })
        .collect();
    Ok(page(rows, limit))
}

pub(super) async fn search(
    path: PathBuf,
    filter: &Filter,
    limit: u32,
) -> Result<Page<RequestRow>, LogsError> {
    let Some(pool) = open(path).await? else {
        return Ok(page(Vec::new(), limit));
    };
    let mut sql = QueryBuilder::new(
        "SELECT q.ts, q.run_id, q.event, q.method, q.host, q.port, q.path, q.status, q.rule,
                q.reason
         FROM requests q JOIN runs r ON r.run_id = q.run_id",
    );
    filter.push_requests(&mut sql);
    sql.push(" ORDER BY q.ts DESC, q.id DESC");
    limited(&mut sql, limit);
    let rows = sql.build().fetch_all(&pool).await.map_err(query_error)?;
    let rows = rows
        .iter()
        .map(|row| RequestRow {
            ts: row.get("ts"),
            run_id: row.get("run_id"),
            event: row.get("event"),
            method: row.get("method"),
            host: row.get("host"),
            port: row.get("port"),
            path: row.get("path"),
            status: row.get("status"),
            rule: row.get("rule"),
            reason: row.get("reason"),
        })
        .collect();
    Ok(page(rows, limit))
}
