use std::error::Error;
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pass,
    Warn,
    Fail,
}

/// The outcome of one check, shown as one line.
#[derive(Debug, Clone)]
pub struct CheckResult {
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
    /// How to fix a warning or failure.
    pub hint: Option<String>,
}

impl CheckResult {
    pub(super) fn pass(name: &'static str, detail: impl Into<String>) -> Self {
        Self {
            name,
            status: Status::Pass,
            detail: detail.into(),
            hint: None,
        }
    }

    pub(super) fn warn(
        name: &'static str,
        detail: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            status: Status::Warn,
            hint: Some(hint.into()),
            ..Self::pass(name, detail)
        }
    }

    pub(super) fn fail(
        name: &'static str,
        detail: impl Into<String>,
        hint: impl Into<String>,
    ) -> Self {
        Self {
            status: Status::Fail,
            ..Self::warn(name, detail, hint)
        }
    }
}

impl fmt::Display for CheckResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self.status {
            Status::Pass => "ok  ",
            Status::Warn => "warn",
            Status::Fail => "FAIL",
        };
        write!(f, "{label} {}: {}", self.name, self.detail)?;
        match &self.hint {
            Some(hint) => write!(f, " ({hint})"),
            None => Ok(()),
        }
    }
}

/// The required checks that failed.
#[derive(Debug)]
pub struct PreflightError {
    pub failures: Vec<CheckResult>,
}

impl fmt::Display for PreflightError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "prerequisite checks failed")?;
        for failure in &self.failures {
            write!(f, "; {}: {}", failure.name, failure.detail)?;
            if let Some(hint) = &failure.hint {
                write!(f, " ({hint})")?;
            }
        }
        Ok(())
    }
}

impl Error for PreflightError {}

pub(super) fn require(results: Vec<CheckResult>) -> Result<(), PreflightError> {
    let failures: Vec<CheckResult> = results
        .into_iter()
        .filter(|result| result.status == Status::Fail)
        .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(PreflightError { failures })
    }
}
