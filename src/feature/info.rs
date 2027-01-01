//! Agent-oriented documentation served by `sour info [TOPIC]`.
//!
//! [`TOPICS`] drives both the directory and the pages. The pages are Markdown so that their
//! examples need no escaping.

#[cfg(test)]
mod tests;

pub struct Topic {
    pub name: &'static str,
    pub summary: &'static str,
    pub page: &'static str,
}

pub const TOPICS: &[Topic] = &[
    Topic {
        name: "general",
        summary: "What sour is, its commands and the end-to-end workflow",
        page: include_str!("info/general.md"),
    },
    Topic {
        name: "setup",
        summary: "Prerequisites, installing them and sour doctor",
        page: include_str!("info/setup.md"),
    },
    Topic {
        name: "config",
        summary: "sour.toml: one file for the image and the policy, and extends",
        page: include_str!("info/config.md"),
    },
    Topic {
        name: "image",
        summary: "sour image build: the golden VM image",
        page: include_str!("info/image.md"),
    },
    Topic {
        name: "policy",
        summary: "Policy file format, matching rules and sour policy check",
        page: include_str!("info/policy.md"),
    },
    Topic {
        name: "secrets",
        summary: "Adding API keys on the host with [[inject]]",
        page: include_str!("info/secrets.md"),
    },
    Topic {
        name: "run",
        summary: "sour run: working in a VM and stopping it",
        page: include_str!("info/run.md"),
    },
    Topic {
        name: "volume",
        summary: "sour volume: disks that keep data between runs",
        page: include_str!("info/volume.md"),
    },
    Topic {
        name: "discover",
        summary: "Finding what a VM tried to reach and turning it into policy rules",
        page: include_str!("info/discover.md"),
    },
    Topic {
        name: "logs",
        summary: "The request database, run folders and denied requests",
        page: include_str!("info/logs.md"),
    },
];

/// The page listing every topic with its one-line summary.
pub fn directory() -> String {
    let width = TOPICS.iter().map(|t| t.name.len()).max().unwrap_or(0);
    let mut out = String::from("TOPICS\n");
    for topic in TOPICS {
        out.push_str(&format!("  {:<width$}  {}\n", topic.name, topic.summary));
    }
    out.push_str("\nrun: sour info <topic>\nstart with: sour info general\n");
    out
}

/// The page for `name`, or `None` if there is no such topic.
pub fn topic(name: &str) -> Option<&'static str> {
    TOPICS.iter().find(|t| t.name == name).map(|t| t.page)
}

pub fn names() -> Vec<&'static str> {
    TOPICS.iter().map(|t| t.name).collect()
}
