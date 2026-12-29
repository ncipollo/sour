use serde::Deserialize;

/// The policy file as written by the user.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub version: i64,
    #[serde(default)]
    pub allow: Vec<Rule>,
}

/// One `[[allow]]` entry.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub host: String,
    #[serde(default = "default_ports")]
    pub ports: Vec<i64>,
}

fn default_ports() -> Vec<i64> {
    vec![443]
}
