//! Deny-by-default network policy: the TOML file users write, its compiled form and the matcher.
//!
//! The rules are documented in `docs/policy.md`. Every proxy backend must implement them
//! identically, and `fixtures/policy/` holds the shared test vectors.

mod compile;
mod env;
mod error;
mod extend;
mod host;
mod include;
mod inject;
mod inline;
mod load;
mod matcher;
mod method;
mod model;
mod path;
mod target;
mod template;
mod token;

pub use compile::{CompiledPolicy, CompiledRule, MatchKind, compile};
pub use error::{EnvError, InjectError, PolicyError, RuleError};
pub(crate) use extend::override_rules;
pub use extend::{Loaded, extend, load_extended};
pub use include::included_files;
pub use inject::CompiledInjection;
pub use inline::{from_table, layer};
pub use load::{load, parse};
pub use matcher::Access;
pub use model::{DenyRule, Injection, Policy, Rule};
pub use target::Target;
pub use template::{Part, Source, TemplateError, ValueTemplate};

/// The only policy file and compiled policy version understood by this build.
pub const VERSION: i64 = 1;
