// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A password as it is typed: the text of a password field (ADR 1123).
//!
//! The characters live in a buffer of fixed size that is overwritten
//! with zeros when the secret is cleared, taken or dropped, so that no
//! copy is left behind by a growing allocation. A secret has no `Debug`,
//! no `Clone` and no `Display`: it is never formatted, logged or copied,
//! and what the screens draw of it, or the screen reader says, is its
//! number of characters ([`Secret::chars`]). Its bytes leave it once,
//! with [`Secret::take`], into the request to authd(8), which wipes them
//! as soon as the request is written.

/// The most bytes a secret holds: as many as a password authd(8) takes
/// (`accounts::PASSWORD_MAX`).
pub const SECRET_MAX: usize = 1024;

/// A password being typed.
pub struct Secret {
    bytes: Box<[u8; SECRET_MAX]>,
    len: usize,
    chars: usize,
}

impl Default for Secret {
    fn default() -> Secret {
        Secret::new()
    }
}

impl Secret {
    /// An empty secret.
    pub fn new() -> Secret {
        Secret { bytes: Box::new([0; SECRET_MAX]), len: 0, chars: 0 }
    }

    /// Adds `typed` at the end. Returns whether it fit: a character past
    /// [`SECRET_MAX`] bytes is not taken.
    pub fn push(&mut self, typed: char) -> bool {
        let mut encoded = [0u8; 4];
        let encoded = typed.encode_utf8(&mut encoded).as_bytes();
        let Some(end) = self.len.checked_add(encoded.len()).filter(|&end| end <= SECRET_MAX) else {
            return false;
        };
        self.bytes[self.len..end].copy_from_slice(encoded);
        self.len = end;
        self.chars += 1;
        true
    }

    /// Takes the last character away, as Backspace does.
    pub fn pop(&mut self) {
        let Some(last) = self.as_str().chars().next_back() else { return };
        let start = self.len - last.len_utf8();
        self.bytes[start..self.len].fill(0);
        self.len = start;
        self.chars -= 1;
    }

    /// Empties it.
    pub fn clear(&mut self) {
        self.bytes[..self.len].fill(0);
        std::hint::black_box(&self.bytes);
        (self.len, self.chars) = (0, 0);
    }

    /// How many characters it holds, which is all the screens show of
    /// it.
    pub fn chars(&self) -> usize {
        self.chars
    }

    /// Whether it holds nothing.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Its bytes, for the request that carries them to authd, and
    /// empties it. The caller wipes them once the request is written
    /// (`accounts::wipe`).
    pub fn take(&mut self) -> Vec<u8> {
        let bytes = self.bytes[..self.len].to_vec();
        self.clear();
        bytes
    }

    /// Whether `other` holds the same password, as a new one typed twice
    /// must: every byte is looked at, whatever differs first.
    pub fn same(&self, other: &Secret) -> bool {
        let differs =
            self.bytes.iter().zip(other.bytes.iter()).fold(0, |acc, (a, b)| acc | (a ^ b));
        std::hint::black_box(differs) == 0 && self.len == other.len
    }

    /// Its text: only UTF-8 is ever pushed.
    fn as_str(&self) -> &str {
        str::from_utf8(&self.bytes[..self.len]).unwrap_or_default()
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_secrets_are_the_same_only_when_every_byte_is() {
        let typed = |text: &str| {
            let mut secret = Secret::new();
            text.chars().for_each(|c| assert!(secret.push(c)));
            secret
        };
        assert!(typed("pässwörd").same(&typed("pässwörd")));
        assert!(!typed("pässwörd").same(&typed("pässwört")));
        assert!(!typed("pass").same(&typed("passw")));
        assert!(typed("").same(&Secret::new()));
        let mut popped = typed("passw");
        popped.pop();
        assert!(popped.same(&typed("pass")));
    }

    #[test]
    fn a_secret_counts_characters_and_gives_its_bytes_once() {
        let mut secret = Secret::new();
        for typed in "pässwörd".chars() {
            assert!(secret.push(typed));
        }
        assert_eq!(secret.chars(), 8);
        secret.pop();
        secret.pop();
        assert_eq!(secret.chars(), 6);
        assert_eq!(secret.take(), "pässwö".as_bytes());
        assert!(secret.is_empty());
        assert_eq!(secret.chars(), 0);
        assert!(secret.take().is_empty());
        // Backspace on nothing does nothing.
        secret.pop();
        assert_eq!(secret.chars(), 0);
    }

    #[test]
    fn what_was_typed_is_zeros_after_it_is_cleared_or_taken() {
        let mut secret = Secret::new();
        "hunter2".chars().for_each(|typed| assert!(secret.push(typed)));
        secret.clear();
        assert!(secret.bytes.iter().all(|&byte| byte == 0));
        "hunter2".chars().for_each(|typed| assert!(secret.push(typed)));
        let _taken = secret.take();
        assert!(secret.bytes.iter().all(|&byte| byte == 0));
        "ab€".chars().for_each(|typed| assert!(secret.push(typed)));
        secret.pop();
        assert_eq!(&secret.bytes[..3], b"ab\0");
    }

    #[test]
    fn a_secret_takes_no_more_than_it_holds() {
        let mut secret = Secret::new();
        for _ in 0..SECRET_MAX / 4 {
            assert!(secret.push('😀'));
        }
        assert!(!secret.push('a'));
        assert_eq!(secret.chars(), SECRET_MAX / 4);
        secret.pop();
        assert!(secret.push('a'));
        assert!(!secret.push('😀'), "three bytes are left");
        assert!(secret.push('b'));
        assert_eq!(secret.chars(), SECRET_MAX / 4 + 1);
    }
}
