// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How Alpine's package manager orders versions, which OSV's `Alpine`
//! ranges use (ADR 0647).
//!
//! A version is digits separated by dots, then an optional letter, any
//! number of suffixes (`_alpha`, `_beta`, `_pre`, `_rc` before the release;
//! `_cvs`, `_svn`, `_git`, `_hg`, `_p` after it, each with an optional
//! number), an optional `~` and a commit hash, and an optional `-rN`
//! revision. [`compare`] reads two versions as `apk-tools` does (its
//! `src/version.c`), token by token: the first token that differs decides,
//! and when one version ends first the longer one is greater unless what
//! it adds is a pre-release suffix. A part after the first that starts
//! with `0` is compared as text, so `1.02` is below `1.1` and `1.5` is
//! above `1.05`.
//!
//! The tests are comparisons that `apk-tools`' own `test/unit/version.data`
//! holds, and a few of the same kinds.

use std::cmp::Ordering;

/// What a token of a version is, in the order that decides which of two
/// versions that end at different tokens is the greater.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    InitialDigit,
    Digit,
    Letter,
    Suffix,
    SuffixNumber,
    CommitHash,
    Revision,
    End,
    Invalid,
}

/// How far a suffix puts a version before or after the release: those
/// below [`SUFFIX_NONE`] come before it.
const SUFFIXES: [&str; 10] = ["alpha", "beta", "pre", "rc", "", "cvs", "svn", "git", "hg", "p"];
const SUFFIX_NONE: usize = 4;

/// The token being read, and what follows it.
struct Token<'a> {
    kind: Kind,
    /// The token's text, which a part with a leading zero is compared by.
    text: &'a str,
    number: u64,
    /// The suffix's place in [`SUFFIXES`].
    suffix: usize,
    rest: &'a str,
}

impl<'a> Token<'a> {
    fn first(version: &'a str) -> Token<'a> {
        let mut token =
            Token { kind: Kind::InitialDigit, text: "", number: 0, suffix: 0, rest: version };
        token.digits();
        token
    }

    /// Reads the digits at the start of the rest as the token's number.
    fn digits(&mut self) {
        let end = self.rest.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(self.rest.len());
        let (text, rest) = self.rest.split_at(end);
        self.text = text;
        self.rest = rest;
        // A number too long for 64 bits is as large as one can be.
        self.number = text
            .bytes()
            .fold(0u64, |n, b| n.saturating_mul(10).saturating_add(u64::from(b - b'0')));
        if text.is_empty() {
            self.kind = Kind::Invalid;
        }
    }

    /// Reads the token after this one.
    fn advance(&mut self) {
        let Some(&first) = self.rest.as_bytes().first() else {
            self.kind = Kind::End;
            return;
        };
        match first {
            b'a'..=b'z' if self.kind <= Kind::Digit => {
                self.text = &self.rest[..1];
                self.rest = &self.rest[1..];
                self.kind = Kind::Letter;
            }
            b'.' | b'0'..=b'9' if self.kind <= Kind::Digit => {
                if first == b'.' {
                    self.rest = &self.rest[1..];
                }
                self.kind = Kind::Digit;
                self.digits();
            }
            // A digit straight after a letter is a digit token, as in
            // apk-tools' next_token: `1.2a3` is 1, 2, a, 3.
            b'0'..=b'9' if self.kind == Kind::Letter => {
                self.kind = Kind::Digit;
                self.digits();
            }
            b'0'..=b'9' if self.kind == Kind::Suffix => {
                self.kind = Kind::SuffixNumber;
                self.digits();
            }
            b'_' if self.kind <= Kind::SuffixNumber => self.suffix(),
            b'~' if self.kind < Kind::CommitHash => {
                let rest = &self.rest[1..];
                let end = rest.bytes().position(|b| !b.is_ascii_hexdigit()).unwrap_or(rest.len());
                self.text = &rest[..end];
                self.rest = &rest[end..];
                self.kind = if end == 0 { Kind::Invalid } else { Kind::CommitHash };
            }
            b'-' if self.kind < Kind::Revision => match self.rest.strip_prefix("-r") {
                Some(rest) => {
                    self.rest = rest;
                    self.kind = Kind::Revision;
                    self.digits();
                }
                None => self.kind = Kind::Invalid,
            },
            _ => self.kind = Kind::Invalid,
        }
    }

    fn suffix(&mut self) {
        let rest = &self.rest[1..];
        let end = rest.bytes().position(|b| !b.is_ascii_lowercase()).unwrap_or(rest.len());
        self.text = &rest[..end];
        self.rest = &rest[end..];
        match SUFFIXES.iter().position(|&s| !s.is_empty() && s == self.text) {
            Some(place) => {
                self.suffix = place;
                self.kind = Kind::Suffix;
            }
            None => self.kind = Kind::Invalid,
        }
    }

    /// Compares this token with `other`, of the same kind.
    fn compare(&self, other: &Token<'_>) -> Ordering {
        match self.kind {
            Kind::Digit if self.text.starts_with('0') || other.text.starts_with('0') => {
                self.text.cmp(other.text)
            }
            Kind::InitialDigit | Kind::Digit | Kind::SuffixNumber | Kind::Revision => {
                self.number.cmp(&other.number)
            }
            Kind::Suffix => self.suffix.cmp(&other.suffix),
            _ => self.text.cmp(other.text),
        }
    }

    fn is_pre_release(&self) -> bool {
        self.kind == Kind::Suffix && self.suffix < SUFFIX_NONE
    }
}

/// Orders two Alpine package versions.
#[must_use]
pub fn compare(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (Token::first(a), Token::first(b));
    while a.kind == b.kind && a.kind < Kind::End {
        let order = a.compare(&b);
        if order != Ordering::Equal {
            return order;
        }
        a.advance();
        b.advance();
    }
    if a.kind == b.kind {
        return Ordering::Equal;
    }
    // The versions agree as far as the shorter goes: the longer is the
    // greater, unless what it adds comes before a release.
    if a.is_pre_release() {
        return Ordering::Less;
    }
    if b.is_pre_release() {
        return Ordering::Greater;
    }
    b.kind.cmp(&a.kind)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Checks each line of `table`, `A < B`, `A = B` or `A > B`, both ways
    /// round.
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
    fn numbers_compare_part_by_part_and_a_longer_version_is_greater() {
        check(
            "1.0.4-r3 < 1.0.4-r4
             1.0.4-r4 < 1.6
             1.2.1 > 1.2
             1.2.11 < 1.2.12.1
             0.12.3 > 0.12
             2.59 < 20050718-r1
             1.2.3 = 1.2.3
             0.2.0-r1 = 0.2.0-r1",
        );
    }

    #[test]
    fn a_revision_is_above_no_revision_and_ordered_by_its_number() {
        check(
            "1.2.2-r1 > 1.2.2
             2.3.0b-r1 < 2.3.0b-r2
             2.18.3-r10 > 2.18.3-r9
             1.05-r18 < 1.05-r19",
        );
    }

    #[test]
    fn pre_release_suffixes_come_before_the_release_and_post_release_ones_after() {
        check(
            "1.1 > 1.1_alpha1
             0.1.0_alpha < 0.1.0
             0.1.0_alpha2 > 0.1.0_alpha
             1.3_alpha < 1.3_alpha2
             0.8_beta1 < 0.8_beta2
             1.0_alpha < 1.0_beta
             1.0_beta < 1.0_pre
             1.0_pre < 1.0_rc
             1.0_rc1 < 1.0
             1.0 < 1.0_cvs
             1.0_cvs < 1.0_svn
             1.0_svn < 1.0_git
             1.0_git < 1.0_hg
             1.0_hg < 1.0_p
             3.1_p16 < 3.1_p17
             4.2.52_p2-r1 < 4.2.52_p4-r2
             1.0_p1 > 1.0",
        );
    }

    #[test]
    fn a_letter_after_the_digits_sorts_above_the_bare_number() {
        check(
            "2.3.0b-r1 > 2.3.0
             2.3.0b-r4 > 0.12.1
             1.0 < 1.0a
             1.0a < 1.0b",
        );
    }

    #[test]
    fn a_digit_straight_after_a_letter_is_a_number() {
        check(
            "1.2a3 < 1.2a4
             1.2a3 > 1.2a
             1.2a9 < 1.2a10
             1.2a3 < 1.2b",
        );
        assert_ne!(compare("1.2a3", "1.2a4"), Ordering::Equal);
        assert_ne!(Token::first("1.2a3").kind, Kind::Invalid);
    }

    #[test]
    fn a_part_that_starts_with_zero_compares_as_text() {
        check(
            "1.02 < 1.03-r1
             1.05-r18 < 1.5
             1.00_beta2 < 1.39
             1.02.07 < 1.02.10-r1
             1.06-r6 < 006",
        );
    }

    #[test]
    fn a_commit_hash_comes_after_the_numbers_and_before_the_revision() {
        check(
            "1.0~abc < 1.0~abd
             1.0 < 1.0~abc
             1.0~abc < 1.0~abc-r1",
        );
    }

    #[test]
    fn a_version_that_is_not_one_still_has_an_order() {
        check(
            "1.0 < 1.0bc
             1.0bc = 1.0bd",
        );
    }
}
