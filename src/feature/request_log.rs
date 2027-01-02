//! The database of network requests, `~/.sour/requests.db`. The proxy addon writes the requests;
//! this module creates the schema and records each run.

#[cfg(test)]
mod tests;

use std::error::Error;
use std::fmt;
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePool, SqlitePoolOptions};

/// The schema version that the addon accepts. It matches `PRAGMA user_version` in the migration.
pub const SCHEMA_VERSION: i64 = 1;
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// The file name inside the data directory.
pub fn db_path(data_dir: &Path) -> PathBuf {
    data_dir.join("requests.db")
}

/// What a row of `runs` is made of at the start.
#[derive(Debug, Clone)]
pub struct RunRecord {
    pub run_id: String,
    pub kind: RunKind,
    /// The image cloned, or the image being built.
    pub image: String,
    /// The policy file, or for a build the definition file.
    pub policy: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunKind {
    Run,
    ImageBuild,
}

impl RunKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Run => "run",
            Self::ImageBuild => "image-build",
        }
    }
}

#[derive(Debug)]
pub struct RequestLogError {
    path: PathBuf,
    reason: String,
}

impl RequestLogError {
    fn new(path: &Path, reason: impl fmt::Display) -> Self {
        Self {
            path: path.to_owned(),
            reason: reason.to_string(),
        }
    }
}

impl fmt::Display for RequestLogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cannot record requests in {}: {}",
            self.path.display(),
            self.reason
        )
    }
}

impl Error for RequestLogError {}

/// A connection to the database, for recording what happened to a run.
pub struct RequestLog {
    path: PathBuf,
    pool: SqlitePool,
}

impl RequestLog {
    /// Opens the database, creating it readable only by the user, and applies the schema.
    pub async fn open(data_dir: &Path) -> Result<Self, RequestLogError> {
        let path = db_path(data_dir);
        let fail = |reason: &dyn fmt::Display| RequestLogError::new(&path, reason);
        // Before SQLite does, so that the file and the WAL files made beside it are private.
        OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)
            .map_err(|error| fail(&error))?;
        let options = SqliteConnectOptions::new()
            .filename(&path)
            .journal_mode(SqliteJournalMode::Wal)
            .busy_timeout(BUSY_TIMEOUT);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await
            .map_err(|error| fail(&error))?;
        sqlx::migrate!("./migrations")
            .run(&pool)
            .await
            .map_err(|error| fail(&error))?;
        Ok(Self { path, pool })
    }

    /// Adds the run, with its start time.
    pub async fn start_run(&self, run: &RunRecord) -> Result<(), RequestLogError> {
        sqlx::query(
            "INSERT INTO runs (run_id, kind, image, policy, started_at)
             VALUES (?, ?, ?, ?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        )
        .bind(&run.run_id)
        .bind(run.kind.as_str())
        .bind(&run.image)
        .bind(&run.policy)
        .execute(&self.pool)
        .await
        .map(drop)
        .map_err(|error| RequestLogError::new(&self.path, error))
    }

    /// Records the image that the run saved, once saving has succeeded.
    pub async fn set_saved_to(&self, run_id: &str, image: &str) -> Result<(), RequestLogError> {
        sqlx::query("UPDATE runs SET saved_to = ? WHERE run_id = ?")
            .bind(image)
            .bind(run_id)
            .execute(&self.pool)
            .await
            .map(drop)
            .map_err(|error| RequestLogError::new(&self.path, error))
    }

    /// Adds a row for something the run did that is not a request, such as a policy reload that
    /// failed.
    pub async fn record_event(
        &self,
        run_id: &str,
        event: &str,
        reason: &str,
    ) -> Result<(), RequestLogError> {
        sqlx::query(
            "INSERT INTO requests (run_id, ts, event, reason)
             VALUES (?, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'), ?, ?)",
        )
        .bind(run_id)
        .bind(event)
        .bind(reason)
        .execute(&self.pool)
        .await
        .map(drop)
        .map_err(|error| RequestLogError::new(&self.path, error))
    }

    /// Sets the end time. A run that is killed never gets here, and keeps a null `ended_at`.
    pub async fn end_run(&self, run_id: &str) -> Result<(), RequestLogError> {
        sqlx::query(
            "UPDATE runs SET ended_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') WHERE run_id = ?",
        )
        .bind(run_id)
        .execute(&self.pool)
        .await
        .map(drop)
        .map_err(|error| RequestLogError::new(&self.path, error))
    }
}
