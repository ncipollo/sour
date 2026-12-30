//! Text and JSON output. Hosts and paths come from the guest, so text output escapes whatever
//! could move the cursor or forge a line.

use serde::Serialize;

use crate::feature::logs::{Page, RequestRow, RunRow, SummaryRow};

/// The page as JSON, one document.
pub fn json<T: Serialize>(page: &Page<T>) -> String {
    serde_json::to_string_pretty(page).unwrap_or_else(|error| format!("{{\"error\":\"{error}\"}}"))
}

/// Control characters and backslashes as escapes, so each value stays on one line.
pub fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\\' => escaped.push_str("\\\\"),
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            character if character.is_control() => {
                escaped.push_str(&format!("\\u{{{:x}}}", u32::from(character)));
            }
            character => escaped.push(character),
        }
    }
    escaped
}

fn cell(value: &Option<String>) -> String {
    value.as_deref().map_or_else(|| "-".to_owned(), escape)
}

fn number(value: Option<i64>) -> String {
    value.map_or_else(|| "-".to_owned(), |value| value.to_string())
}

fn table(header: &[&str], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = header.iter().map(|name| name.chars().count()).collect();
    for row in rows {
        for (width, value) in widths.iter_mut().zip(row) {
            *width = (*width).max(value.chars().count());
        }
    }
    let line = |values: Vec<&str>| {
        let cells: Vec<String> = values
            .iter()
            .zip(&widths)
            .map(|(value, width)| format!("{value:<width$}"))
            .collect();
        format!("{}\n", cells.join("  ").trim_end())
    };
    let mut out = line(header.to_vec());
    for row in rows {
        out.push_str(&line(row.iter().map(String::as_str).collect()));
    }
    out
}

/// What follows a table that was cut off.
pub fn truncation<T>(page: &Page<T>) -> Option<String> {
    page.truncated.then(|| {
        format!(
            "showing the first {} rows; narrow the filters or raise --limit",
            page.limit
        )
    })
}

pub fn runs(page: &Page<RunRow>) -> String {
    let rows: Vec<Vec<String>> = page
        .rows
        .iter()
        .map(|run| {
            vec![
                escape(&run.run_id),
                escape(&run.kind),
                escape(&run.image),
                cell(&run.saved_to),
                escape(&run.policy),
                escape(&run.started_at),
                cell(&run.ended_at),
                run.requests.to_string(),
            ]
        })
        .collect();
    let header = [
        "RUN", "KIND", "IMAGE", "SAVED_TO", "POLICY", "STARTED", "ENDED", "REQUESTS",
    ];
    table(&header, &rows)
}

pub fn summary(page: &Page<SummaryRow>) -> String {
    let rows: Vec<Vec<String>> = page
        .rows
        .iter()
        .map(|row| {
            vec![
                row.count.to_string(),
                escape(&row.event),
                cell(&row.method),
                format!("{}:{}", cell(&row.host), number(row.port)),
                cell(&row.path),
                cell(&row.reason),
                escape(&row.last_seen),
            ]
        })
        .collect();
    table(
        &[
            "COUNT",
            "EVENT",
            "METHOD",
            "HOST:PORT",
            "PATH",
            "REASON",
            "LAST_SEEN",
        ],
        &rows,
    )
}

pub fn search(page: &Page<RequestRow>) -> String {
    let rows: Vec<Vec<String>> = page
        .rows
        .iter()
        .map(|row| {
            vec![
                escape(&row.ts),
                escape(&row.run_id),
                escape(&row.event),
                cell(&row.method),
                format!("{}:{}", cell(&row.host), number(row.port)),
                cell(&row.path),
                number(row.status),
                cell(&row.reason),
            ]
        })
        .collect();
    table(
        &[
            "TIME",
            "RUN",
            "EVENT",
            "METHOD",
            "HOST:PORT",
            "PATH",
            "STATUS",
            "REASON",
        ],
        &rows,
    )
}
