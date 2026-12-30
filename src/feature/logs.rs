//! Questions about what was requested, answered from `~/.sour/requests.db`.

mod filter;
mod query;
pub mod render;
#[cfg(test)]
mod tests;

use std::error::Error;
use std::fmt;
use std::path::Path;

use serde::Serialize;
use tokio::runtime::Runtime;

use crate::feature::request_log::db_path;

pub use filter::{Filter, Outcome};

/// The most rows a query gives back unless told otherwise.
pub const DEFAULT_LIMIT: u32 = 100;

#[derive(Debug)]
pub enum LogsError {
    NoHome,
    /// The database is of a version that this `sour` does not know.
    Version(i64),
    Query(String),
}

impl fmt::Display for LogsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHome => write!(f, "no home directory; set HOME"),
            Self::Version(found) => write!(
                f,
                "the request database has schema version {found}; upgrade sour to read it"
            ),
            Self::Query(reason) => write!(f, "cannot read the request database: {reason}"),
        }
    }
}

impl Error for LogsError {}

/// One page of rows. `truncated` says that more matched than `limit`.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Page<T> {
    pub limit: u32,
    pub truncated: bool,
    pub rows: Vec<T>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct RunRow {
    pub run_id: String,
    pub kind: String,
    pub image: String,
    pub saved_to: Option<String>,
    pub policy: String,
    pub started_at: String,
    /// Null while the run is going, and for a run that was killed.
    pub ended_at: Option<String>,
    pub requests: i64,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct SummaryRow {
    pub host: Option<String>,
    pub port: Option<i64>,
    pub method: Option<String>,
    pub path: Option<String>,
    pub event: String,
    pub reason: Option<String>,
    pub count: i64,
    pub first_seen: String,
    pub last_seen: String,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct RequestRow {
    pub ts: String,
    pub run_id: String,
    pub event: String,
    pub method: Option<String>,
    pub host: Option<String>,
    pub port: Option<i64>,
    pub path: Option<String>,
    pub status: Option<i64>,
    pub rule: Option<String>,
    pub reason: Option<String>,
}

/// Lists runs, newest first.
pub fn runs(data_dir: &Path, filter: &Filter, limit: u32) -> Result<Page<RunRow>, LogsError> {
    block_on(query::runs(db_path(data_dir), filter, limit))
}

/// Groups requests by destination and outcome, most frequent first.
pub fn summary(
    data_dir: &Path,
    filter: &Filter,
    limit: u32,
) -> Result<Page<SummaryRow>, LogsError> {
    block_on(query::summary(db_path(data_dir), filter, limit))
}

/// Lists requests, newest first.
pub fn search(data_dir: &Path, filter: &Filter, limit: u32) -> Result<Page<RequestRow>, LogsError> {
    block_on(query::search(db_path(data_dir), filter, limit))
}

fn block_on<T>(work: impl Future<Output = Result<T, LogsError>>) -> Result<T, LogsError> {
    let runtime = Runtime::new().map_err(|error| LogsError::Query(error.to_string()))?;
    runtime.block_on(work)
}
