// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How Debian's package manager orders versions, which OSV's `Debian` and
//! `Ubuntu` ranges use (ADR 0647).
//!
//! A version is `[epoch:]upstream[-revision]` (Debian Policy 5.6.12): the
//! epoch is the number before the first colon, 0 when there is none, and
//! the revision is what follows the last hyphen, empty when there is none.
//! [`compare`] orders the epochs as numbers, then the upstream versions,
//! then the revisions, each by the policy's algorithm: the text is read
//! as runs of non-digits and runs of digits, in turn; non-digits compare
//! character by character with `~` before everything, even the end of the
//! text, then letters, then every other character; digits compare as
//! numbers, and no digits is 0.
//!
//! The tests are the policy's own examples and `deb-version(7)`'s.

use std::cmp::Ordering;

/// The parts of a version: its epoch, upstream version and revision.
fn split(version: &str) -> (u64, &str, &str) {
    let (epoch, rest) = match version.split_once(':') {
        Some((epoch, rest)) if !epoch.is_empty() && epoch.bytes().all(|b| b.is_ascii_digit()) => {
            (epoch.parse().unwrap_or(u64::MAX), rest)
        }
        _ => (0, version),
    };
    match rest.rsplit_once('-') {
        Some((upstream, revision)) => (epoch, upstream, revision),
        None => (epoch, rest, ""),
    }
}

/// Where a character sorts in a run of non-digits: `~` first, the end of
/// the text next, then letters, then the rest.
fn weight(byte: Option<u8>) -> i32 {
    match byte {
        Some(b'~') => -1,
        None => 0,
        Some(b) if b.is_ascii_alphabetic() => i32::from(b),
        Some(b) => i32::from(b) + 256,
    }
}

/// Orders two upstream versions or two revisions.
fn compare_part(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while !a.is_empty() || !b.is_empty() {
        let text_a = a.iter().position(u8::is_ascii_digit).unwrap_or(a.len());
        let text_b = b.iter().position(u8::is_ascii_digit).unwrap_or(b.len());
        let (letters_a, letters_b) = (&a[..text_a], &b[..text_b]);
        for i in 0..letters_a.len().max(letters_b.len()) {
            let order = weight(letters_a.get(i).copied()).cmp(&weight(letters_b.get(i).copied()));
            if order != Ordering::Equal {
                return order;
            }
        }
        a = &a[text_a..];
        b = &b[text_b..];
        let digits_a = a.iter().position(|d| !d.is_ascii_digit()).unwrap_or(a.len());
        let digits_b = b.iter().position(|d| !d.is_ascii_digit()).unwrap_or(b.len());
        let order = compare_numbers(&a[..digits_a], &b[..digits_b]);
        if order != Ordering::Equal {
            return order;
        }
        a = &a[digits_a..];
        b = &b[digits_b..];
    }
    Ordering::Equal
}

/// Orders two runs of digits as numbers of any length: without their
/// leading zeros, the longer is the greater, else they compare as text.
fn compare_numbers(a: &[u8], b: &[u8]) -> Ordering {
    let strip = |digits: &[u8]| {
        let zeros = digits.iter().take_while(|&&d| d == b'0').count();
        digits[zeros..].to_vec()
    };
    let (a, b) = (strip(a), strip(b));
    a.len().cmp(&b.len()).then_with(|| a.cmp(&b))
}

/// Orders two Debian package versions.
#[must_use]
pub fn compare(a: &str, b: &str) -> Ordering {
    let ((epoch_a, upstream_a, revision_a), (epoch_b, upstream_b, revision_b)) =
        (split(a), split(b));
    epoch_a
        .cmp(&epoch_b)
        .then_with(|| compare_part(upstream_a, upstream_b))
        .then_with(|| compare_part(revision_a, revision_b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(table: &str) {
        for line in table.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let [a, op, b] = line.split(' ').collect::<Vec<_>>()[..] else {
                panic!("{line}: not a comparison");
            };
            let (order, back) = match op {
                "<" => (Ordering::Less, Ordering::Greater),
                "=" => (Ordering::Equal, Ordering::Equal),
                ">" => (Ordering::Greater, Ordering::Less),
                _ => panic!("{line}: not an operator"),
            };
            assert_eq!(compare(a, b), order, "{line}");
            assert_eq!(compare(b, a), back, "{line}, reversed");
        }
    }

    #[test]
    fn a_tilde_sorts_before_everything_even_the_end() {
        // Policy 5.6.12: "~~", "~~a", "~", the empty string, "a" in order.
        check(
            "1.0~~ < 1.0~~a
             1.0~~a < 1.0~
             1.0~ < 1.0
             1.0 < 1.0a
             1.0~rc1 < 1.0
             1.0~rc1 < 1.0~rc2",
        );
    }

    #[test]
    fn letters_sort_before_other_characters() {
        // Policy: "all the letters sort earlier than all the non-letters".
        check(
            "1.0a < 1.0+
             1.0+dfsg < 1.0+dfsg1
             2.7.4+dfsg < 2.7.4+dfsg-1",
        );
    }

    #[test]
    fn digits_compare_as_numbers_of_any_length() {
        check(
            "1.2 < 1.10
             1.002 = 1.2
             1.09 < 1.10
             2.38 < 2.38.1
             1.0.0 > 1.0
             99999999999999999999999 < 100000000000000000000000",
        );
    }

    #[test]
    fn an_epoch_outranks_everything_after_it() {
        // deb-version(7): the epoch is compared first, and is 0 when absent.
        check(
            "1:1.0 > 2.0
             0:1.0 = 1.0
             1:1.0 < 2:0.1
             1:2.0-1 > 1:1.9-9",
        );
    }

    #[test]
    fn the_revision_is_what_follows_the_last_hyphen() {
        check(
            "1.0-1 < 1.0-2
             1.0-1 > 1.0
             1.0-0 = 1.0
             1.0-01 = 1.0-1
             1.0-1ubuntu1 > 1.0-1
             1.0-1ubuntu1 < 1.0-1ubuntu2
             1.0-1~bpo12+1 < 1.0-1
             1-2-3 > 1-2-2
             1-2-3 > 1-1-9",
        );
    }

    #[test]
    fn an_epoch_that_is_no_number_is_part_of_the_version() {
        assert_eq!(split("a:1.0-1"), (0, "a:1.0", "1"));
        assert_eq!(split("2:1.0"), (2, "1.0", ""));
        assert_eq!(split("1.0-2-3"), (0, "1.0-2", "3"));
    }
}
