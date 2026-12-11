// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The password policy (ADR 1116): an administrator's choice, off until
//! one turns it on, of what a new password must be.
//!
//! Off, Dukovo forces nothing on a password (ADR 0218): an empty, short
//! or common one gets a plain warning, and the person who answers it
//! decides. On, authd(8) refuses a new password that is shorter than its
//! least length, that is on [`COMMON`], the list of the passwords people
//! use most, or that holds the account's name; each of the last two may
//! be let through. It asks for nothing else, as NIST SP 800-63B-4 advises:
//! no mix of kinds of characters, and no change after a time, which lead
//! people to passwords that are easier to guess.
//!
//! [`POLICY`] holds it, root's to write and anyone's to read, so that a
//! program can tell a person before it sends their new password; authd
//! alone decides.

use std::fmt::Write as _;
use std::ops::RangeInclusive;

/// The policy, when it is on: absent, it is off.
pub const POLICY: &str = "/system/settings/password-policy";

/// The passwords people use most: one a line, lowercase, in byte order,
/// from the common-passwords port.
pub const COMMON: &str = "/system/resources/passwords/common";

/// The least lengths a policy may ask for, in characters.
pub const LEAST: RangeInclusive<usize> = 8..=64;

/// The least length a policy asks for when none is given: what NIST SP
/// 800-63B-4 (3.1.1.2) asks of a password that is the only step of a
/// sign-in.
pub const DEFAULT_LEAST: usize = 15;

/// The shortest name a password is checked for: a shorter one is in too
/// many words.
const NAME_LEAST: usize = 3;

/// What the file says first.
const HEADER: &str = "# The password policy (ADR 1116), written by authd: user policy changes it.";

/// A policy that is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    /// The least length of a password, in characters.
    pub least: usize,
    /// Whether a password on [`COMMON`] is refused.
    pub common: bool,
    /// Whether a password that holds its account's name is refused.
    pub name: bool,
}

impl Default for Policy {
    /// The policy `user policy on` turns on.
    fn default() -> Policy {
        Policy { least: DEFAULT_LEAST, common: true, name: true }
    }
}

impl Policy {
    /// The policy in the text of [`POLICY`], with the lines it could not
    /// read, which leave their rules at the default.
    pub fn parse(text: &str) -> (Policy, Vec<String>) {
        let mut policy = Policy::default();
        let mut unread = Vec::new();
        let yes = |value: &str| match value {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        };
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let read = line.split_once(' ').and_then(|(key, value)| match key {
                "least" => {
                    policy.least = value.parse().ok().filter(|least| LEAST.contains(least))?;
                    Some(())
                }
                "common" => {
                    policy.common = yes(value)?;
                    Some(())
                }
                "name" => {
                    policy.name = yes(value)?;
                    Some(())
                }
                _ => None,
            });
            if read.is_none() {
                unread.push(line.to_string());
            }
        }
        (policy, unread)
    }

    /// Its text, as [`Policy::parse`] reads it.
    pub fn text(&self) -> String {
        let word = |yes: bool| if yes { "yes" } else { "no" };
        let mut text = format!("{HEADER}\n");
        let _ = writeln!(text, "least {}", self.least);
        let _ = writeln!(text, "common {}", word(self.common));
        let _ = writeln!(text, "name {}", word(self.name));
        text
    }

    /// It in words, as `user policy` says it.
    pub fn words(&self) -> String {
        let mut words = format!("a new password has {} characters at least", self.least);
        let mut refused = Vec::new();
        if self.common {
            refused.push("is one of the passwords people use most");
        }
        if self.name {
            refused.push("holds the account's name");
        }
        if !refused.is_empty() {
            let _ = write!(words, ", and is refused if it {}", refused.join(" or "));
        }
        words
    }

    /// Why it refuses `password` for the account `name`, if it does.
    pub fn refusal(&self, name: &str, password: &[u8], common: &Common<'_>) -> Option<String> {
        let length = length(password);
        let why = if length < self.least {
            format!("it has {length} characters, and the policy asks for {} at least", self.least)
        } else if self.common && common.holds(password) {
            "it is one of the passwords people use most, which are tried first".into()
        } else if self.name && holds_name(name, password) {
            "it holds the account's name".into()
        } else {
            return None;
        };
        Some(format!("the password policy refuses it: {why} (ACC-116)"))
    }
}

/// The warning a new password gets while no policy is on, if it gets one:
/// for an empty or short one ([`crate::password_warning`]), and one of the
/// passwords people use most.
pub fn warning(name: &str, password: &[u8], common: &Common<'_>) -> Option<String> {
    let text = String::from_utf8_lossy(password);
    crate::password_warning(name, &text).or_else(|| {
        common
            .holds(password)
            .then(|| "This is one of the passwords people use most, which are tried first.".into())
    })
}

/// A password's length in characters, or in bytes when it is not UTF-8.
fn length(password: &[u8]) -> usize {
    std::str::from_utf8(password).map_or(password.len(), |text| text.chars().count())
}

/// Whether `password` holds the name `name`, in any case: never for a
/// name shorter than [`NAME_LEAST`].
fn holds_name(name: &str, password: &[u8]) -> bool {
    if name.chars().count() < NAME_LEAST {
        return false;
    }
    let lower = |text: &str| text.to_lowercase();
    match std::str::from_utf8(password) {
        Ok(text) => lower(text).contains(&lower(name)),
        Err(_) => {
            let password = password.to_ascii_lowercase();
            let name = name.to_ascii_lowercase().into_bytes();
            password.windows(name.len()).any(|window| window == name)
        }
    }
}

/// The text of [`COMMON`]: the passwords people use most, one a line,
/// lowercase and in byte order.
#[derive(Clone, Copy, Debug, Default)]
pub struct Common<'a>(pub &'a str);

impl Common<'_> {
    /// Whether it holds `password`, in any case: a search of its lines in
    /// halves, each time from the start of the line at the middle.
    pub fn holds(&self, password: &[u8]) -> bool {
        let wanted = password.to_ascii_lowercase();
        let text = self.0.as_bytes();
        // The lines that start in `low..high` are those left; each bound
        // is the start of a line, or the end of the text.
        let (mut low, mut high) = (0, text.len());
        while low < high {
            let middle = low + (high - low) / 2;
            let start =
                text[low..middle].iter().rposition(|&b| b == b'\n').map_or(low, |i| low + i + 1);
            let end =
                text[start..].iter().position(|&b| b == b'\n').map_or(text.len(), |i| start + i);
            match text[start..end].cmp(&wanted) {
                std::cmp::Ordering::Equal => return !wanted.is_empty(),
                std::cmp::Ordering::Less => low = end + 1,
                std::cmp::Ordering::Greater => high = start,
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "000000\n123456\nletmein\npassword\npassword1\nqwerty\n";

    #[test]
    fn the_list_is_searched_in_halves_for_any_case() {
        let common = Common(LIST);
        for held in ["000000", "123456", "letmein", "password", "Password1", "QWERTY"] {
            assert!(common.holds(held.as_bytes()), "{held}");
        }
        for not in ["", "0", "1234567", "passwor", "password12", "zzzzzz", "letmein\n"] {
            assert!(!common.holds(not.as_bytes()), "{not:?}");
        }
        // A list with no line break at its end, and none at all.
        assert!(Common("aaa\nbbb").holds(b"bbb"));
        assert!(Common("aaa").holds(b"aaa"));
        assert!(!Common("").holds(b"aaa"));
        // Every line of a longer list is found, and what is between not.
        let lines: Vec<String> = (0..1000).map(|n| format!("{:05}", n * 2)).collect();
        let text = lines.join("\n") + "\n";
        let common = Common(&text);
        for n in 0..1000 {
            assert!(common.holds(format!("{:05}", n * 2).as_bytes()));
            assert!(!common.holds(format!("{:05}", n * 2 + 1).as_bytes()));
        }
    }

    #[test]
    fn the_file_reads_back_and_keeps_the_default_for_what_it_cannot_read() {
        let policy = Policy { least: 12, common: false, name: true };
        assert_eq!(Policy::parse(&policy.text()), (policy, Vec::new()));
        let (read, unread) = Policy::parse("least 7\ncommon maybe\nname no\nlonger yes\n");
        assert_eq!(read, Policy { least: DEFAULT_LEAST, common: true, name: false });
        assert_eq!(unread, ["least 7", "common maybe", "longer yes"]);
        assert_eq!(Policy::parse("").0, Policy::default());
    }

    #[test]
    fn a_policy_refuses_short_common_and_named_passwords() {
        let common = Common(LIST);
        let policy = Policy { least: 8, common: true, name: true };
        let refusal = |password: &str| policy.refusal("alice", password.as_bytes(), &common);
        assert_eq!(
            refusal("short").unwrap(),
            "the password policy refuses it: it has 5 characters, and the policy asks for 8 at \
             least (ACC-116)"
        );
        assert!(refusal("Password1").unwrap().contains("people use most"));
        assert!(refusal("my-ALICE-pass").unwrap().contains("holds the account's name"));
        assert_eq!(refusal("correct horse"), None);
        // Characters are counted, not bytes.
        assert!(refusal("éééééééé").is_none());
        assert!(refusal("ééééééé").is_some());
        // A name shorter than three is not looked for.
        assert_eq!(policy.refusal("al", b"pal-of-mine", &common), None);
        let lenient = Policy { least: 8, common: false, name: false };
        assert_eq!(lenient.refusal("alice", b"password1", &common), None);
        assert_eq!(lenient.refusal("alice", b"alice-alice", &common), None);
        // Bytes that are not UTF-8 are counted and searched as bytes.
        assert!(policy.refusal("alice", b"\xffALICE\xff\xff\xff", &common).is_some());
    }

    #[test]
    fn with_no_policy_a_common_password_gets_a_warning() {
        let common = Common(LIST);
        assert!(warning("alice", b"letmein", &common).unwrap().contains("7 characters"));
        assert!(warning("alice", b"password1", &common).unwrap().contains("people use most"));
        assert_eq!(warning("alice", b"correct horse", &common), None);
    }

    #[test]
    fn a_policy_says_what_it_asks() {
        assert_eq!(
            Policy::default().words(),
            "a new password has 15 characters at least, and is refused if it is one of the \
             passwords people use most or holds the account's name"
        );
        let lenient = Policy { least: 8, common: false, name: false };
        assert_eq!(lenient.words(), "a new password has 8 characters at least");
    }
}
