// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A person's security keys and smart cards (ADR 0990): what they stand in
//! for the password at, and how authd(8) lists them.
//!
//! An answer to [`Request::SecurityKeys`](crate::request::Request::SecurityKeys)
//! is `here` or `away`, then each key with a tab before it: its number, its
//! kind, its uses, when it was added and last used, and its label.
//!
//! ```text
//! here
//! 1 security-key sign-in,elevate 1767225600 1767312000 Blue key
//! 2 card elevate 1767225600 0 Work card
//! ```

/// The most keys an account has.
pub const KEYS_MAX: usize = 16;

/// The most characters of a key's label.
pub const LABEL_MAX: usize = 64;

/// The most bytes of a PIN: what a security key takes (CTAP 2.1, 6.5.1). A
/// card's is shorter.
pub const PIN_MAX: usize = 63;

/// What a ticket starts with. authd answers a right proof with one, which
/// goes where the password goes.
pub const TICKET: &str = "key-ticket:";

/// What a key is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyKind {
    /// A FIDO2 security key.
    SecurityKey,
    /// A PIV smart card.
    Card,
}

impl KeyKind {
    /// Its word, as requests and files have it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            KeyKind::SecurityKey => "security-key",
            KeyKind::Card => "card",
        }
    }

    /// The kind of `word`.
    #[must_use]
    pub fn of(word: &str) -> Option<KeyKind> {
        [KeyKind::SecurityKey, KeyKind::Card].into_iter().find(|kind| kind.word() == word)
    }
}

/// What a key stands in for the password at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyUse {
    /// Signing in at the computer and unlocking the screen.
    SignIn,
    /// Doing something as an administrator, or for a managed person.
    Elevate,
}

impl KeyUse {
    /// Both.
    pub const ALL: [KeyUse; 2] = [KeyUse::SignIn, KeyUse::Elevate];

    /// Its word, as requests, files and `--for` have it.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            KeyUse::SignIn => "sign-in",
            KeyUse::Elevate => "elevate",
        }
    }

    /// The use of `word`.
    #[must_use]
    pub fn of(word: &str) -> Option<KeyUse> {
        KeyUse::ALL.into_iter().find(|one| one.word() == word)
    }

    /// The words of `uses`, a comma between.
    #[must_use]
    pub fn words(uses: &[KeyUse]) -> String {
        uses.iter().map(|one| one.word()).collect::<Vec<_>>().join(",")
    }

    /// The uses of `words`, as [`KeyUse::words`] writes them: one at least,
    /// and none twice.
    #[must_use]
    pub fn list(words: &str) -> Option<Vec<KeyUse>> {
        let uses: Vec<KeyUse> = words.split(',').map(KeyUse::of).collect::<Option<_>>()?;
        let twice = uses.iter().enumerate().any(|(at, one)| uses[..at].contains(one));
        (!twice).then_some(uses)
    }
}

/// Whether `label` can be a key's: a text with something to see, on one
/// line, of at most [`LABEL_MAX`] characters.
#[must_use]
pub fn label_ok(label: &str) -> bool {
    !label.trim().is_empty()
        && label.chars().count() <= LABEL_MAX
        && !label.chars().any(char::is_control)
}

/// A key, as authd lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyShown {
    /// Its number among the account's, which no later one gets.
    pub number: u32,
    /// What it is.
    pub kind: KeyKind,
    /// What it stands in for the password at.
    pub uses: Vec<KeyUse>,
    /// When it was added, in seconds since 1970.
    pub added: i64,
    /// When it was last used, in seconds since 1970.
    pub used: Option<i64>,
    /// What the person calls it.
    pub label: String,
}

/// The keys of an account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeysShown {
    /// Whether a key can be used where the asker is: at the computer itself.
    pub here: bool,
    /// The keys, by their numbers.
    pub keys: Vec<KeyShown>,
}

impl KeysShown {
    /// Whether the person can use a key for `what` where the asker is.
    #[must_use]
    pub fn offers(&self, what: KeyUse) -> bool {
        self.here && self.keys.iter().any(|key| key.uses.contains(&what))
    }

    /// Its words in authd's answer.
    #[must_use]
    pub fn words(&self) -> String {
        let keys = self.keys.iter().map(|key| {
            let (kind, uses) = (key.kind.word(), KeyUse::words(&key.uses));
            let used = key.used.unwrap_or(0);
            format!("\t{} {kind} {uses} {} {used} {}", key.number, key.added, key.label)
        });
        std::iter::once(if self.here { "here" } else { "away" }.to_string()).chain(keys).collect()
    }

    /// The keys that `words` says, as [`KeysShown::words`] made them.
    #[must_use]
    pub fn from_words(words: &str) -> Option<KeysShown> {
        let mut words = words.split('\t');
        let here = match words.next()? {
            "here" => true,
            "away" => false,
            _ => return None,
        };
        let keys = words.map(KeyShown::from_words).collect::<Option<_>>()?;
        Some(KeysShown { here, keys })
    }
}

impl KeyShown {
    fn from_words(words: &str) -> Option<KeyShown> {
        let mut words = words.splitn(6, ' ');
        Some(KeyShown {
            number: words.next()?.parse().ok()?,
            kind: KeyKind::of(words.next()?)?,
            uses: KeyUse::list(words.next()?)?,
            added: words.next()?.parse().ok()?,
            used: words.next()?.parse().ok().map(|used| (used != 0).then_some(used))?,
            label: words.next()?.to_string(),
        })
    }
}

/// The words of every prompt that a security key or card answers, so that they
/// are the same wherever somebody is asked.
pub mod words {
    /// Asks for the PIN in a terminal.
    pub const PIN: &str = "Security key PIN, or only Enter for a key that reads your finger: ";
    /// Said under the PIN's field on a screen.
    pub const FINGER: &str = "If your key reads fingerprints, press only Enter.";
    /// What to do once the PIN was typed.
    pub const TOUCH: &str = "Plug in your security key if it is not, and touch it when it blinks.";
    /// Said when authd itself does not answer.
    pub const NO_ANSWER: &str = "Security keys do not answer now. Use your password";
    /// Goes from the password to the key.
    pub const USE_KEY: &str = "Use a security key";
    /// Goes back from the key to the password.
    pub const USE_PASSWORD: &str = "Use your password";
    /// The field of the PIN.
    pub const FIELD: &str = "Security key PIN";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listed_keys_come_back_as_they_were() {
        let keys = KeysShown {
            here: true,
            keys: vec![
                KeyShown {
                    number: 1,
                    kind: KeyKind::SecurityKey,
                    uses: KeyUse::ALL.to_vec(),
                    added: 1_767_225_600,
                    used: Some(1_767_312_000),
                    label: "Blue key, on my ring".into(),
                },
                KeyShown {
                    number: 7,
                    kind: KeyKind::Card,
                    uses: vec![KeyUse::Elevate],
                    added: 1_767_225_600,
                    used: None,
                    label: "Ana's card".into(),
                },
            ],
        };
        assert_eq!(KeysShown::from_words(&keys.words()), Some(keys));
        let none = KeysShown::default();
        assert_eq!(KeysShown::from_words(&none.words()), Some(none));
        for bad in ["", "yes", "here\t", "here\t1 card elevate 5 0", "here\t1 tag elevate 5 0 x"] {
            assert_eq!(KeysShown::from_words(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_key_is_offered_only_at_the_computer_and_for_its_uses() {
        let key = "1 security-key sign-in 5 0 x";
        let offers = |words: &str, what| KeysShown::from_words(words).unwrap().offers(what);
        assert!(offers(&format!("here\t{key}"), KeyUse::SignIn));
        assert!(!offers(&format!("here\t{key}"), KeyUse::Elevate));
        assert!(!offers(&format!("away\t{key}"), KeyUse::SignIn));
    }

    #[test]
    fn uses_are_named_once_and_at_least_one() {
        assert_eq!(KeyUse::list("elevate"), Some(vec![KeyUse::Elevate]));
        assert_eq!(KeyUse::list("sign-in,elevate"), Some(KeyUse::ALL.to_vec()));
        for bad in ["", "sign-in,", "elevate,elevate", "ssh", "sign-in, elevate"] {
            assert_eq!(KeyUse::list(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_label_is_one_short_line() {
        assert!(label_ok("Blue key") && label_ok(&"ü".repeat(LABEL_MAX)));
        for bad in ["", "  ", "a\tb", "a\nb", "\u{7f}", &"x".repeat(LABEL_MAX + 1)] {
            assert!(!label_ok(bad), "{bad:?}");
        }
    }
}
