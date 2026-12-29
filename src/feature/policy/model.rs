use serde::Deserialize;

use crate::feature::policy::ValueTemplate;

/// The policy file as written by the user.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pub version: i64,
    #[serde(default)]
    pub allow: Vec<Rule>,
    #[serde(default)]
    pub inject: Vec<Injection>,
}

/// One `[[allow]]` entry.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub host: String,
    #[serde(default = "default_ports")]
    pub ports: Vec<i64>,
}

/// One `[[inject]]` entry: a header the proxy adds to requests for a host.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Injection {
    pub host: String,
    pub header: String,
    pub value: ValueTemplate,
}

fn default_ports() -> Vec<i64> {
    vec![443]
}
