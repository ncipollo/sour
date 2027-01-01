use std::error::Error;
use std::fmt;
use std::hash::{BuildHasher, RandomState};
use std::process;
use std::str::FromStr;

/// Every VM that `sour` may delete on its own starts with this.
pub const THROWAWAY_PREFIX: &str = "sour-run-";
const ID_LENGTH: usize = 8;

/// A VM or image name that `tart` cannot mistake for an option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmName(pub(super) String);

impl VmName {
    pub fn new(name: impl Into<String>) -> Result<Self, InvalidVmName> {
        let name = name.into();
        if name.is_empty() || name.starts_with('-') {
            return Err(InvalidVmName(name));
        }
        Ok(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for VmName {
    type Err = InvalidVmName;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::new(name)
    }
}

#[derive(Debug)]
pub struct InvalidVmName(String);

impl fmt::Display for InvalidVmName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid VM name {:?}", self.0)
    }
}

impl Error for InvalidVmName {}

/// The name of a VM that `sour` created for one run: `sour-run-<process id>-<random>`.
///
/// Only these can be deleted, so the golden image and the user's own VMs are out of reach.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThrowawayName {
    name: VmName,
    owner: u32,
}

impl ThrowawayName {
    /// A new name owned by this process.
    pub fn generate() -> Self {
        let owner = process::id();
        // `RandomState` is randomly keyed, which is enough to keep names apart.
        let id = RandomState::new().hash_one(owner) as u32;
        Self {
            name: VmName(format!("{THROWAWAY_PREFIX}{owner}-{id:08x}")),
            owner,
        }
    }

    /// Recognizes a name made by [`ThrowawayName::generate`].
    pub fn parse(name: &str) -> Option<Self> {
        let (owner, id) = name.strip_prefix(THROWAWAY_PREFIX)?.split_once('-')?;
        if id.len() != ID_LENGTH || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        Some(Self {
            name: VmName(name.to_owned()),
            owner: owner.parse().ok().filter(|&pid| pid > 0)?,
        })
    }

    pub fn name(&self) -> &VmName {
        &self.name
    }

    /// The process that created the VM.
    pub fn owner(&self) -> u32 {
        self.owner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_names_that_look_like_options() {
        assert!(VmName::new("--net-softnet").is_err());
        assert!(VmName::new("").is_err());
        assert!(VmName::new("ghcr.io/org/image@sha256:ab").is_ok());
    }

    #[test]
    fn generated_names_are_unique_and_recognized() {
        let first = ThrowawayName::generate();
        assert_ne!(first, ThrowawayName::generate());
        assert_eq!(
            ThrowawayName::parse(first.name().as_str()),
            Some(first.clone())
        );
        assert_eq!(first.owner(), process::id());
    }

    #[test]
    fn does_not_claim_other_vms() {
        for name in [
            "sour-golden-base",
            "sour-run-",
            "sour-run-mine",
            "sour-run-12-xyz",
            "sour-run-0-0123abcd",
            "my-sour-run-1-0123abcd",
        ] {
            assert_eq!(ThrowawayName::parse(name), None, "{name}");
        }
    }
}
