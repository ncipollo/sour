//! What the user asked to see, and the SQL that says it. Values are always bound, never spliced.

use sqlx::{QueryBuilder, Sqlite};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Allowed,
    Denied,
}

#[derive(Debug, Default, Clone)]
pub struct Filter {
    /// A run id, or the name of its VM, `sour-run-<id>`.
    pub run: Option<String>,
    /// Matches the image a run cloned or built, or the one it saved.
    pub image: Option<String>,
    /// An exact host, or `*.domain` for its subdomains.
    pub host: Option<String>,
    /// An exact path, or a prefix ending in `/*`.
    pub path: Option<String>,
    pub method: Option<String>,
    pub outcome: Option<Outcome>,
    /// UTC, as a date or a date and time. Compared with each request's `ts`.
    pub since: Option<String>,
    pub until: Option<String>,
    /// Include the `CONNECT` rows that a request row repeats.
    pub connects: bool,
}

impl Filter {
    /// Adds ` WHERE ...` for requests, which are `requests q` joined to `runs r`.
    pub(super) fn push_requests(&self, sql: &mut QueryBuilder<Sqlite>) {
        sql.push(" WHERE 1 = 1");
        if let Some(run) = &self.run {
            let id = run.strip_prefix("sour-run-").unwrap_or(run);
            sql.push(" AND q.run_id = ").push_bind(id.to_owned());
        }
        self.push_image(sql);
        if let Some(host) = &self.host {
            push_host(sql, host);
        }
        if let Some(path) = &self.path {
            push_path(sql, path);
        }
        if let Some(method) = &self.method {
            sql.push(" AND q.method = ")
                .push_bind(method.to_ascii_uppercase());
        }
        match self.outcome {
            Some(Outcome::Allowed) => sql.push(" AND q.event = 'allow'"),
            Some(Outcome::Denied) => sql.push(" AND q.event IN ('deny', 'blocked_protocol')"),
            None => sql.push(""),
        };
        if let Some(since) = &self.since {
            sql.push(" AND q.ts >= ").push_bind(since.clone());
        }
        if let Some(until) = &self.until {
            sql.push(" AND q.ts < ").push_bind(until.clone());
        }
        if !self.connects {
            // An allowed HTTPS request has a row for its CONNECT and one for itself, and a tunnel
            // that was only recorded has a CONNECT row too. Count the request.
            sql.push(
                " AND NOT (q.method = 'CONNECT' AND (q.event = 'allow' OR q.status IS NULL \
                 AND q.event = 'deny'))",
            );
        }
    }

    /// Adds ` WHERE ...` for runs, which are `runs r`.
    pub(super) fn push_runs(&self, sql: &mut QueryBuilder<Sqlite>) {
        sql.push(" WHERE 1 = 1");
        if let Some(run) = &self.run {
            let id = run.strip_prefix("sour-run-").unwrap_or(run);
            sql.push(" AND r.run_id = ").push_bind(id.to_owned());
        }
        self.push_image(sql);
        if let Some(since) = &self.since {
            sql.push(" AND r.started_at >= ").push_bind(since.clone());
        }
        if let Some(until) = &self.until {
            sql.push(" AND r.started_at < ").push_bind(until.clone());
        }
    }

    fn push_image(&self, sql: &mut QueryBuilder<Sqlite>) {
        if let Some(image) = &self.image {
            sql.push(" AND (r.image = ").push_bind(image.clone());
            sql.push(" OR r.saved_to = ").push_bind(image.clone());
            sql.push(")");
        }
    }
}

fn push_host(sql: &mut QueryBuilder<Sqlite>, host: &str) {
    match host.strip_prefix("*.") {
        Some(domain) => {
            let pattern = format!("%.{}", like_escape(&domain.to_ascii_lowercase()));
            sql.push(" AND lower(q.host) LIKE ").push_bind(pattern);
            sql.push(" ESCAPE '\\'");
        }
        None => {
            sql.push(" AND lower(q.host) = ")
                .push_bind(host.to_ascii_lowercase());
        }
    }
}

fn push_path(sql: &mut QueryBuilder<Sqlite>, path: &str) {
    match path.strip_suffix("/*") {
        Some(prefix) => {
            let pattern = format!("{}/%", like_escape(prefix));
            sql.push(" AND (q.path = ").push_bind(prefix.to_owned());
            sql.push(" OR q.path LIKE ").push_bind(pattern);
            sql.push(" ESCAPE '\\')");
        }
        None => {
            sql.push(" AND q.path = ").push_bind(path.to_owned());
        }
    }
}

fn like_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '%' | '_' | '\\') {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}
