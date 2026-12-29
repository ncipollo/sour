//! Deny-by-default network policy: the TOML file users write, its compiled form and the matcher.
//!
//! The rules are documented in `docs/policy.md`. Every proxy backend must implement them
//! identically, and `fixtures/policy/` holds the shared test vectors.

mod compile;
mod error;
mod host;
mod load;
mod matcher;
mod model;
mod target;

pub use compile::{CompiledPolicy, CompiledRule, MatchKind, compile};
pub use error::PolicyError;
pub use load::{load, parse};
pub use model::{Policy, Rule};
pub use target::Target;

/// The only policy file and compiled policy version understood by this build.
pub const VERSION: i64 = 1;
