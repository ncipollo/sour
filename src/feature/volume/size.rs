use std::error::Error;
use std::fmt;
use std::str::FromStr;

const UNITS: [(char, u64); 3] = [('T', 1 << 40), ('G', 1 << 30), ('M', 1 << 20)];

/// The most a volume can hold, written as a whole number of `M`, `G` or `T` (powers of 1024).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Size(u64);

impl Size {
    pub(super) fn from_bytes(bytes: u64) -> Option<Self> {
        (bytes > 0).then_some(Self(bytes))
    }

    pub fn bytes(self) -> u64 {
        self.0
    }
}

impl FromStr for Size {
    type Err = InvalidSize;

    fn from_str(value: &str) -> Result<Self, InvalidSize> {
        UNITS
            .iter()
            .find_map(|&(unit, scale)| {
                let count = value.strip_suffix(unit)?;
                let count: u64 = count.parse().ok().filter(|&count| count > 0)?;
                count.checked_mul(scale)
            })
            .map(Self)
            .ok_or_else(|| InvalidSize(value.to_owned()))
    }
}

/// In the largest unit that loses nothing.
impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match UNITS
            .iter()
            .find(|(_, scale)| self.0.is_multiple_of(*scale))
        {
            Some((unit, scale)) => write!(f, "{}{unit}", self.0 / scale),
            None => write!(f, "{}B", self.0),
        }
    }
}

#[derive(Debug)]
pub struct InvalidSize(String);

impl fmt::Display for InvalidSize {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid size {:?}: use a form like 500M, 50G or 1T",
            self.0
        )
    }
}

impl Error for InvalidSize {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_powers_of_1024() {
        let bytes = |value: &str| value.parse::<Size>().unwrap().bytes();
        assert_eq!(bytes("500M"), 524_288_000);
        assert_eq!(bytes("50G"), 53_687_091_200);
        assert_eq!(bytes("1T"), 1_099_511_627_776);
    }

    #[test]
    fn displays_as_written() {
        for value in ["500M", "50G", "1T"] {
            assert_eq!(value.parse::<Size>().unwrap().to_string(), value);
        }
    }

    #[test]
    fn rejects_other_forms() {
        for value in [
            "",
            "50",
            "G",
            "0G",
            "-1G",
            "1.5G",
            "50g",
            "50GB",
            "99999999999T",
        ] {
            assert!(value.parse::<Size>().is_err(), "{value:?}");
        }
    }
}
