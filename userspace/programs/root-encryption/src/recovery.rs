// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The recovery key: 128 random bits as 48 digits in eight groups, which
//! are on every keyboard, can be read out over the telephone, and are known
//! to people from BitLocker. Each group is a multiple of 11, so that a digit
//! read or typed wrong is told at once and by its group (ADR 0981).

use std::fmt;

use zeroize::{Zeroize as _, Zeroizing};

use crate::{Error, random};

/// Its groups.
pub const GROUPS: usize = 8;
/// The digits of each.
pub const DIGITS: usize = 6;

/// What each group is a multiple of.
const CHECK: u32 = 11;

/// A recovery key, wiped when dropped.
pub struct RecoveryKey(Zeroizing<[u16; GROUPS]>);

/// Why a text is no recovery key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    /// It is something else: letters, or not eight groups of six digits.
    Form,
    /// This group, counted from 1, was read or typed wrong.
    Group(usize),
}

impl RecoveryKey {
    /// A new key.
    ///
    /// # Errors
    ///
    /// If the kernel gives no random bytes.
    pub fn new() -> Result<RecoveryKey, Error> {
        let bytes = random::<{ 2 * GROUPS }>()?;
        let groups = std::array::from_fn(|i| u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]));
        Ok(RecoveryKey(Zeroizing::new(groups)))
    }

    /// Reads a key as a person types it: its digits, with or without
    /// hyphens or spaces between them.
    ///
    /// # Errors
    ///
    /// What is [`Wrong`] with it.
    pub fn parse(text: &str) -> Result<RecoveryKey, Wrong> {
        let mut digits = Zeroizing::new([0u32; GROUPS * DIGITS]);
        let mut count = 0;
        for char in text.chars().filter(|char| !matches!(char, '-' | ' ')) {
            let digit = char.to_digit(10).ok_or(Wrong::Form)?;
            *digits.get_mut(count).ok_or(Wrong::Form)? = digit;
            count += 1;
        }
        if count != digits.len() {
            return Err(Wrong::Form);
        }
        let mut groups = Zeroizing::new([0u16; GROUPS]);
        for (at, group) in digits.chunks(DIGITS).enumerate() {
            let mut value = group.iter().fold(0, |value, digit| value * 10 + digit);
            let half = u16::try_from(value / CHECK).ok().filter(|_| value % CHECK == 0);
            groups[at] = half.ok_or(Wrong::Group(at + 1))?;
            value.zeroize();
        }
        Ok(RecoveryKey(groups))
    }

    /// The key as it is shown and printed: `012345-…`. This text is what
    /// opens the keyslot, on Linux too.
    #[must_use]
    pub fn text(&self) -> Zeroizing<String> {
        let mut text = Zeroizing::new(String::with_capacity(GROUPS * (DIGITS + 1)));
        for (at, group) in self.0.iter().enumerate() {
            if at > 0 {
                text.push('-');
            }
            // Written digit by digit: `format!` would leave copies behind.
            let mut value = u32::from(*group) * CHECK;
            let mut divisor = 10u32.pow(DIGITS as u32 - 1);
            while divisor > 0 {
                text.push(char::from(b'0' + (value / divisor) as u8));
                value %= divisor;
                divisor /= 10;
            }
        }
        text
    }
}

impl fmt::Debug for RecoveryKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryKey(..)")
    }
}

impl fmt::Display for Wrong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Wrong::Form => f.write_str("a recovery key is 48 digits, in eight groups of six"),
            Wrong::Group(group) => {
                write!(f, "group {group} of the recovery key is not right; check its six digits")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_reads_back_however_it_is_typed() {
        for _ in 0..50 {
            let key = RecoveryKey::new().unwrap();
            let text = key.text();
            assert_eq!(text.len(), 55);
            let typed = [text.to_string(), text.replace('-', ""), text.replace('-', " ")];
            for typed in typed {
                assert_eq!(*RecoveryKey::parse(&typed).unwrap().0, *key.0);
            }
        }
        let largest = RecoveryKey(Zeroizing::new([u16::MAX; GROUPS]));
        assert!(largest.text().starts_with("720885-"));
        let smallest = RecoveryKey(Zeroizing::new([0; GROUPS]));
        assert!(smallest.text().ends_with("-000000"));
    }

    /// One digit wrong, or two side by side changed over, is found.
    #[test]
    fn slips_are_told_by_their_group() {
        let text = RecoveryKey::new().unwrap().text();
        for at in (0..text.len()).filter(|at| (at + 1) % 7 != 0) {
            let mut bytes = text.as_bytes().to_vec();
            bytes[at] = if bytes[at] == b'9' { b'0' } else { bytes[at] + 1 };
            let slip = String::from_utf8(bytes).unwrap();
            assert_eq!(RecoveryKey::parse(&slip).err(), Some(Wrong::Group(at / 7 + 1)), "{at}");
            let mut bytes = text.as_bytes().to_vec();
            if at % 7 < 5 && bytes[at] != bytes[at + 1] {
                bytes.swap(at, at + 1);
                let slip = String::from_utf8(bytes).unwrap();
                assert_eq!(RecoveryKey::parse(&slip).err(), Some(Wrong::Group(at / 7 + 1)));
            }
        }
    }

    #[test]
    fn what_is_no_key_is_a_passphrase_perhaps() {
        let long = "1".repeat(49);
        for text in ["", "correct horse", "123456-123456", &long, "１２３４５６"] {
            assert_eq!(RecoveryKey::parse(text).err(), Some(Wrong::Form), "{text}");
        }
        let too_large = ["720896"; 8].join("-");
        assert_eq!(RecoveryKey::parse(&too_large).err(), Some(Wrong::Group(1)));
    }
}
