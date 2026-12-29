use std::error::Error;
use std::fmt;
use std::str::FromStr;

const MAX_LENGTH: usize = 64;
const READ_ONLY_SUFFIX: &str = ":ro";

/// A name that is safe as a file name, as a guest mount point and inside `tart`'s `--disk`.
///
/// Lowercase only, because the host's and the guest's file systems ignore case.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct VolumeName(String);

impl VolumeName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for VolumeName {
    type Err = InvalidVolume;

    fn from_str(name: &str) -> Result<Self, InvalidVolume> {
        let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        let valid = name.len() <= MAX_LENGTH
            && name.bytes().next().is_some_and(plain)
            && name.bytes().all(|b| plain(b) || b == b'-' || b == b'_');
        if valid {
            Ok(Self(name.to_owned()))
        } else {
            Err(InvalidVolume(name.to_owned()))
        }
    }
}

impl fmt::Display for VolumeName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A volume as a run asks for it: `<name>[:ro]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeMount {
    pub name: VolumeName,
    pub read_only: bool,
}

impl FromStr for VolumeMount {
    type Err = InvalidVolume;

    fn from_str(value: &str) -> Result<Self, InvalidVolume> {
        let (name, read_only) = match value.strip_suffix(READ_ONLY_SUFFIX) {
            Some(name) => (name, true),
            None => (value, false),
        };
        Ok(Self {
            name: name.parse()?,
            read_only,
        })
    }
}

#[derive(Debug)]
pub struct InvalidVolume(String);

impl fmt::Display for InvalidVolume {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid volume name {:?}: use up to {MAX_LENGTH} of a-z, 0-9, `-` and `_`, \
             starting with a letter or digit",
            self.0
        )
    }
}

impl Error for InvalidVolume {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_names() {
        for name in ["cache", "a", "0", "build-output_2", &"a".repeat(64)] {
            assert!(name.parse::<VolumeName>().is_ok(), "{name}");
        }
    }

    #[test]
    fn rejects_anything_a_path_or_tart_could_misread() {
        let long = "a".repeat(65);
        for name in [
            "", "-a", "_a", ".", "..", "a/b", "a:ro", "a,b", "a b", "Cache", "é", "a\n", &long,
        ] {
            assert!(name.parse::<VolumeName>().is_err(), "{name:?}");
        }
    }

    #[test]
    fn a_mount_may_be_read_only() {
        let mount: VolumeMount = "cache:ro".parse().unwrap();
        assert_eq!((mount.name.as_str(), mount.read_only), ("cache", true));
        let mount: VolumeMount = "cache".parse().unwrap();
        assert!(!mount.read_only);
        for value in [
            "cache:rw",
            "cache:",
            ":ro",
            "cache:ro:ro",
            "cache:sync=none",
        ] {
            assert!(value.parse::<VolumeMount>().is_err(), "{value}");
        }
    }
}
