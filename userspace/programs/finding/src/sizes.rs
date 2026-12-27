// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The sizes a question asks for: `>10mb`, `<1.5gb`, `10mb..20mb`, and
//! `10mb` for what a list shows as that.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The units, each with its bytes. The first with a name writes it.
const UNITS: [(&str, u64); 14] = [
    ("b", 1),
    ("kb", 1_000),
    ("mb", 1_000_000),
    ("gb", 1_000_000_000),
    ("tb", 1_000_000_000_000),
    ("k", 1_000),
    ("m", 1_000_000),
    ("g", 1_000_000_000),
    ("t", 1_000_000_000_000),
    ("kib", 1 << 10),
    ("mib", 1 << 20),
    ("gib", 1 << 30),
    ("tib", 1 << 40),
    ("", 1),
];

/// The sizes between two, both among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Sizes {
    /// The smallest, in bytes.
    pub least: u64,
    /// The largest.
    pub most: u64,
}

impl Sizes {
    /// The sizes `typed` says, in small letters; none if it says none.
    #[must_use]
    pub fn read(typed: &str) -> Option<Sizes> {
        if typed == "empty" {
            return Some(Sizes { least: 0, most: 0 });
        }
        let one = |typed: &str| size(typed).map(|(bytes, _)| bytes);
        let sizes = if let Some((least, most)) = typed.split_once("..") {
            Sizes { least: one(least)?, most: one(most)? }
        } else if let Some(least) = typed.strip_prefix(">=") {
            Sizes { least: one(least)?, most: u64::MAX }
        } else if let Some(over) = typed.strip_prefix('>') {
            Sizes { least: one(over)?.checked_add(1)?, most: u64::MAX }
        } else if let Some(most) = typed.strip_prefix("<=") {
            Sizes { least: 0, most: one(most)? }
        } else if let Some(under) = typed.strip_prefix('<') {
            Sizes { least: 0, most: one(under)?.checked_sub(1)? }
        } else {
            let (bytes, digit) = size(typed)?;
            let half = digit / 2;
            Sizes { least: bytes - half.min(bytes), most: bytes.saturating_add(half) }
        };
        (sizes.least <= sizes.most).then_some(sizes)
    }

    /// Whether `size` is one of them.
    #[must_use]
    pub fn holds(&self, size: u64) -> bool {
        (self.least..=self.most).contains(&size)
    }
}

/// The size `typed` says, in bytes, and what one more of its last digit is
/// worth.
fn size(typed: &str) -> Option<(u64, u64)> {
    let unit = typed.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(typed.len());
    let (number, unit) = typed.split_at(unit);
    let bytes = UNITS.iter().find(|(name, _)| *name == unit)?.1;
    // Much of the world writes the comma for the point.
    let (whole, part) = number.split_once(['.', ',']).unwrap_or((number, ""));
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(whole) || (number.len() > whole.len() && !digits(part)) || part.len() > 9 {
        return None;
    }
    let mut size = whole.parse::<u64>().ok()?.checked_mul(bytes)?;
    let mut digit = bytes;
    for part in part.bytes() {
        digit /= 10;
        size = size.checked_add(u64::from(part - b'0') * digit)?;
    }
    Some((size, digit))
}

/// A size in the largest unit that says it whole.
struct Whole(u64);

impl fmt::Display for Whole {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let units = UNITS[..5].iter().rev();
        let mut whole =
            units.filter(|(_, bytes)| self.0 >= *bytes && self.0.is_multiple_of(*bytes));
        let (unit, bytes) = whole.next().unwrap_or(&UNITS[0]);
        write!(f, "{}{unit}", self.0 / bytes)
    }
}

/// As it is typed.
impl fmt::Display for Sizes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Sizes { least: 0, most: 0 } => f.write_str("empty"),
            Sizes { least, most: u64::MAX } => {
                match least.checked_sub(1).filter(|&n| n % 10 == 0) {
                    Some(over) => write!(f, ">{}", Whole(over)),
                    None => write!(f, ">={}", Whole(least)),
                }
            }
            Sizes { least: 0, most } => match most.checked_add(1).filter(|&n| n % 10 == 0) {
                Some(under) => write!(f, "<{}", Whole(under)),
                None => write!(f, "<={}", Whole(most)),
            },
            Sizes { least, most } => write!(f, "{}..{}", Whole(least), Whole(most)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Sizes;

    #[test]
    fn sizes_are_read_as_typed() {
        let sizes = |least, most| Some(Sizes { least, most });
        for (typed, read) in [
            (">10mb", sizes(10_000_001, u64::MAX)),
            (">=1kib", sizes(1024, u64::MAX)),
            ("<1.5gb", sizes(0, 1_499_999_999)),
            ("<=1,5k", sizes(0, 1_500)),
            ("10mb..20mb", sizes(10_000_000, 20_000_000)),
            ("empty", sizes(0, 0)),
            // What a list shows as 10 MB.
            ("10mb", sizes(9_500_000, 10_500_000)),
            ("1.2kb", sizes(1_150, 1_250)),
            ("0", sizes(0, 0)),
            ("7", sizes(7, 7)),
        ] {
            assert_eq!(Sizes::read(typed), read, "{typed}");
        }
        for bad in [
            "",
            ">",
            "mb",
            "10xb",
            "1.",
            ".5mb",
            "20mb..10mb",
            "<0",
            "1e9",
            "-1",
            "99999999999999tb",
            "1.2.3",
        ] {
            assert_eq!(Sizes::read(bad), None, "{bad}");
        }
    }

    #[test]
    fn sizes_are_written_so_that_they_read_the_same() {
        for typed in
            [">10mb", ">=1kib", "<1.5gb", "<=1500", "10mb..20mb", "empty", "10mb", "7", ">=3"]
        {
            let sizes = Sizes::read(typed).unwrap();
            let written = sizes.to_string();
            assert_eq!(Sizes::read(&written), Some(sizes), "{typed} as {written}");
        }
        assert_eq!(Sizes::read(">10mb").unwrap().to_string(), ">10mb");
        assert_eq!(Sizes::read("<1gb").unwrap().to_string(), "<1gb");
    }
}
