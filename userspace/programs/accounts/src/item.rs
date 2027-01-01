// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the entries of a keyring are (ADR 0986): passwords of sites, SSH
//! keys, codes that change and the rest, each with its details, which may
//! be listed, its dates, and a password's earlier ones.
//!
//! An entry is a name and a secret, as it always was (ADR 0393), and what
//! [`About`] says of it is kept beside them, as a line of text: in the
//! sealed part of the keyring's file, and in authd's answers.

use std::collections::BTreeMap;

use crate::request::{hex, unhex};
use crate::wipe;

/// The most details of an entry.
pub const DETAILS_MAX: usize = 32;

/// The longest detail, in bytes.
pub const DETAIL_MAX: usize = 4096;

/// How many of a password's earlier ones are kept.
pub const EARLIER_MAX: usize = 10;

/// What an entry is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Something a program or a person keeps, of no kind of its own: a
    /// token, a drive's key.
    #[default]
    Secret,
    /// A password: the details `site` and `user` say where it is good.
    Password,
    /// A passkey's private key: the details `site`, `user` and `id`.
    Passkey,
    /// An SSH private key in OpenSSH's form, without a passphrase; the
    /// detail `public` is its public line.
    SshKey,
    /// An OpenPGP private key, as an export holds it.
    OpenPgpKey,
    /// The password of a Wi-Fi network, whose name is the detail `network`.
    WiFi,
    /// A certificate with its private key, in PEM.
    Certificate,
    /// A text for its owner alone.
    Note,
    /// What makes codes that change (RFC 6238): an `otpauth://` URL.
    OneTimeCode,
}

/// Each kind and its word, in requests and for people to type.
const KINDS: [(Kind, &str); 9] = [
    (Kind::Secret, "secret"),
    (Kind::Password, "password"),
    (Kind::Passkey, "passkey"),
    (Kind::SshKey, "ssh-key"),
    (Kind::OpenPgpKey, "openpgp-key"),
    (Kind::WiFi, "wifi"),
    (Kind::Certificate, "certificate"),
    (Kind::Note, "note"),
    (Kind::OneTimeCode, "one-time-code"),
];

impl Kind {
    /// Its word.
    pub fn word(self) -> &'static str {
        KINDS.iter().find(|(kind, _)| *kind == self).map_or("secret", |(_, word)| word)
    }

    /// The kind whose word is `word`.
    pub fn from_word(word: &str) -> Option<Kind> {
        KINDS.iter().find(|(_, other)| *other == word).map(|(kind, _)| *kind)
    }

    /// The words of all, in the order people are shown them.
    pub fn words() -> impl Iterator<Item = &'static str> {
        KINDS.iter().map(|(_, word)| *word)
    }
}

/// A secret that an entry held before.
#[derive(Clone, PartialEq, Eq)]
pub struct Earlier {
    /// Until when, in seconds since 1970.
    pub until: u64,
    /// The secret.
    pub secret: Vec<u8>,
}

impl Drop for Earlier {
    fn drop(&mut self) {
        wipe(&mut self.secret);
    }
}

/// What is kept of an entry beside its name and its secret.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct About {
    /// What it is.
    pub kind: Kind,
    /// What may be listed of it, by lowercase words: `site`, `user`,
    /// `public`, `comment`.
    pub details: BTreeMap<String, String>,
    /// When it was made, in seconds since 1970; 0 if nobody knows.
    pub made: u64,
    /// When its secret last changed.
    pub changed: u64,
    /// The secrets it had before, the last first: a password's alone.
    pub earlier: Vec<Earlier>,
}

/// Whether `word` may name a detail.
pub fn is_detail(word: &str) -> bool {
    (1..=32).contains(&word.len())
        && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl About {
    /// An entry of `kind` with no details, made at `now`.
    pub fn new(kind: Kind, now: u64) -> About {
        About { kind, made: now, changed: now, ..About::default() }
    }

    /// The detail `word`, empty if there is none.
    pub fn detail(&self, word: &str) -> &str {
        self.details.get(word).map_or("", String::as_str)
    }

    /// What is wrong with its details, if anything.
    ///
    /// # Errors
    ///
    /// A sentence for the person.
    pub fn check(&self) -> Result<(), String> {
        if self.details.len() > DETAILS_MAX {
            return Err(format!("an entry has at most {DETAILS_MAX} details"));
        }
        for (word, value) in &self.details {
            if !is_detail(word) {
                return Err(format!("{word:?} names no detail: use lowercase letters and hyphens"));
            }
            if value.len() > DETAIL_MAX {
                return Err(format!("the detail {word} is longer than {DETAIL_MAX} bytes"));
            }
        }
        Ok(())
    }

    /// It in a line of text, without the earlier secrets: words separated by
    /// spaces, the kind first, then `made=`, `changed=`, `earlier=` and
    /// their number, and `WORD:` and a detail in hexadecimal.
    pub fn text(&self) -> String {
        let mut text = format!("{} made={} changed={}", self.kind.word(), self.made, self.changed);
        if !self.earlier.is_empty() {
            text += &format!(" earlier={}", self.earlier.len());
        }
        for (word, value) in &self.details {
            text += &format!(" {word}:{}", hex(value.as_bytes()));
        }
        text
    }

    /// [`About::text`] with the earlier secrets, each `until:` its time, a
    /// comma and the secret in hexadecimal. The caller wipes it.
    pub fn whole_text(&self) -> String {
        let secrets: usize = self.earlier.iter().map(|one| 2 * one.secret.len() + 32).sum();
        let text = self.text();
        // With its room at once: as it grew, parts would be left behind.
        let mut whole = String::with_capacity(text.len() + secrets);
        whole += &text;
        for Earlier { until, secret } in &self.earlier {
            let mut hexed = hex(secret).into_bytes();
            whole += &format!(" until:{until},");
            whole += std::str::from_utf8(&hexed).unwrap_or_default();
            wipe(&mut hexed);
        }
        whole
    }

    /// Reads either text. What a later version adds, a word with `=`, is
    /// passed over.
    pub fn parse(text: &str) -> Option<About> {
        let mut words = text.split(' ');
        let mut about = About { kind: Kind::from_word(words.next()?)?, ..About::default() };
        for word in words {
            if let Some((name, value)) = word.split_once('=') {
                match name {
                    "made" => about.made = value.parse().ok()?,
                    "changed" => about.changed = value.parse().ok()?,
                    _ => {}
                }
                continue;
            }
            match word.split_once(':')? {
                ("until", value) => {
                    let (until, secret) = value.split_once(',')?;
                    let earlier = Earlier { until: until.parse().ok()?, secret: unhex(secret)? };
                    about.earlier.push(earlier);
                }
                (name, value) => {
                    let value = String::from_utf8(unhex(value)?).ok()?;
                    about.details.insert(name.to_owned(), value);
                }
            }
        }
        (about.check().is_ok() && about.earlier.len() <= EARLIER_MAX).then_some(about)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn password() -> About {
        let mut about = About::new(Kind::Password, 100);
        about.changed = 200;
        about.details.insert("site".into(), "example.org".into());
        about.details.insert("user".into(), "Alice L. ÄÖ:=,".into());
        about.earlier.push(Earlier { until: 200, secret: b"old one".to_vec() });
        about
    }

    #[test]
    fn what_is_said_of_an_entry_reads_back() {
        let about = password();
        assert!(About::parse(&about.whole_text()) == Some(about.clone()));
        let listed = About::parse(&about.text()).unwrap();
        assert!(listed.earlier.is_empty() && listed.details == about.details);
        assert!(about.text().contains(" earlier=1 "), "{}", about.text());
        assert!(!about.text().contains(&hex(b"old one")));
        for word in Kind::words() {
            let about = About::new(Kind::from_word(word).unwrap(), 1);
            assert!(About::parse(&about.text()) == Some(about));
        }
    }

    #[test]
    fn a_later_version_s_word_is_passed_over_and_damage_is_not() {
        assert!(About::parse("password made=1 changed=2 color=red").is_some());
        for wrong in [
            "",
            "pasword made=1",
            "password made=x",
            "password site:xyz",
            "password Site:61",
            "password until:5",
            "password site",
        ] {
            assert!(About::parse(wrong).is_none(), "{wrong}");
        }
    }
}
