// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard of a test app: where each key is, and what it types on
//! the person's layout (ADR 1033).
//!
//! A key event carries the key's evdev code, the character it types on
//! the person's layout and the letter it types on the US layout. A
//! shortcut matches by the first, and by the last on a layout with no
//! Latin letters, so a test of `Ctrl+Z` on a Russian or a French keyboard
//! needs the key the person presses there, not the one the US layout
//! has. [`KeyboardLayout`] holds the letter keys of the layouts the tests need;
//! the digits and the other keys are the US layout's on each.

use dukui_platform::keys::us_latin;
use dukui_platform::{KeyPrints, Named};

/// Names the layout of the keyboard a [`TestApp`](super::TestApp) types on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyboardLayout {
    /// The US layout, whose letters name the keys.
    #[default]
    Us,
    /// The Russian layout, whose letters are Cyrillic: no key types a
    /// Latin one.
    Russian,
    /// The French AZERTY layout: A and Q, and Z and W, change places.
    French,
    /// The German QWERTZ layout: Y and Z change places, and umlauts have
    /// keys of their own.
    German,
}

impl KeyboardLayout {
    /// The rows of letter keys: the code of each row's first key, and
    /// the lower-case letters its keys type in order.
    fn rows(self) -> &'static [(u32, &'static str)] {
        match self {
            KeyboardLayout::Us => &[(16, "qwertyuiop"), (30, "asdfghjkl"), (44, "zxcvbnm")],
            KeyboardLayout::Russian => {
                &[(16, "йцукенгшщзхъ"), (30, "фывапролджэ"), (44, "ячсмитьбю")]
            }
            KeyboardLayout::French => &[(16, "azertyuiop"), (30, "qsdfghjklm"), (44, "wxcvbn")],
            KeyboardLayout::German => &[(16, "qwertzuiopü"), (30, "asdfghjklöä"), (44, "yxcvbnm")],
        }
    }

    /// What the layout's keys print, as the window server's platform tells
    /// it: none for the US layout, which is what a key shows untold.
    pub(super) fn prints(self) -> KeyPrints {
        // The keys beyond the rows of letters whose print the tests look at.
        let marks: &[(u32, char)] = match self {
            KeyboardLayout::Us => return KeyPrints::new(),
            KeyboardLayout::Russian => &[],
            KeyboardLayout::French => &[(50, ',')],
            KeyboardLayout::German => &[(12, 'ß'), (41, '^'), (53, '-')],
        };
        let rows = self.rows().iter().flat_map(|(first, row)| (*first..).zip(row.chars()));
        rows.chain(marks.iter().copied()).collect()
    }

    /// The lower-case letter the key of `code` types, if it is a letter
    /// key.
    pub(super) fn typed_at(self, code: u32) -> Option<char> {
        self.rows().iter().find_map(|(first, row)| {
            let at = usize::try_from(code.checked_sub(*first)?).ok()?;
            row.chars().nth(at)
        })
    }

    /// The code of the key that types the lower-case `letter`.
    fn code_of(self, letter: char) -> Option<u32> {
        self.rows().iter().find_map(|(first, row)| {
            let at = row.chars().position(|typed| typed == letter)?;
            Some(first + u32::try_from(at).ok()?)
        })
    }

    /// The code of the key a person presses to type `character`, or to
    /// reach the shortcut that names it: the key that types it here, or,
    /// for a Latin letter this layout does not type, the key that types
    /// it on the US layout.
    pub(super) fn code_for(self, character: char) -> Option<u32> {
        let lower = character.to_lowercase().next()?;
        self.code_of(lower).or_else(|| us_code(lower))
    }
}

/// The code of the key that types `character` on the US layout, if it is
/// a letter, a digit or a punctuation mark with a key of its own.
fn us_code(character: char) -> Option<u32> {
    const MARKS: [(char, u32); 12] = [
        ('-', 12),
        ('=', 13),
        ('+', 13),
        ('[', 26),
        (']', 27),
        (';', 39),
        ('\'', 40),
        ('`', 41),
        ('\\', 43),
        (',', 51),
        ('.', 52),
        ('/', 53),
    ];
    (1..=53)
        .find(|code| us_latin(*code) == Some(character))
        .or_else(|| MARKS.iter().find_map(|(mark, code)| (*mark == character).then_some(*code)))
}

/// The code of the key `named`.
pub(super) fn named_code(named: Named) -> u32 {
    match named {
        Named::Escape => 1,
        Named::Backspace => 14,
        Named::Tab => 15,
        Named::Enter => 28,
        Named::Control => 29,
        Named::Shift => 42,
        Named::Alt => 56,
        Named::Space => 57,
        Named::CapsLock => 58,
        Named::F(number @ 1..=10) => 58 + u32::from(number),
        Named::NumLock => 69,
        Named::F(11) => 87,
        Named::F(12) => 88,
        Named::F(number @ 13..=24) => 170 + u32::from(number),
        Named::PrintScreen => 99,
        Named::AltGraph => 100,
        Named::Home => 102,
        Named::Up => 103,
        Named::PageUp => 104,
        Named::Left => 105,
        Named::Right => 106,
        Named::End => 107,
        Named::Down => 108,
        Named::PageDown => 109,
        Named::Insert => 110,
        Named::Delete => 111,
        Named::Pause => 119,
        Named::Super => 125,
        Named::ContextMenu => 127,
        Named::F(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_us_layout_types_what_the_platform_says_it_does() {
        for code in 2..=53 {
            if let Some(typed) = us_latin(code) {
                assert_eq!(KeyboardLayout::Us.code_for(typed), Some(code), "{typed}");
            }
        }
        assert_eq!(KeyboardLayout::Us.typed_at(44), Some('z'));
    }

    #[test]
    fn the_russian_key_at_the_us_z_types_cyrillic() {
        assert_eq!(KeyboardLayout::Russian.typed_at(44), Some('я'));
        assert_eq!(KeyboardLayout::Russian.code_for('z'), Some(44));
        assert_eq!(KeyboardLayout::Russian.code_for('Я'), Some(44));
        assert_eq!(KeyboardLayout::Russian.code_for('й'), Some(16));
    }

    #[test]
    fn the_french_z_is_where_the_us_w_is() {
        assert_eq!(KeyboardLayout::French.code_for('z'), Some(17));
        assert_eq!(KeyboardLayout::French.code_for('w'), Some(44));
        assert_eq!(KeyboardLayout::French.typed_at(17), Some('z'));
        assert_eq!(KeyboardLayout::French.typed_at(39), Some('m'));
    }

    #[test]
    fn digits_and_marks_are_the_us_layouts_on_every_layout() {
        assert_eq!(KeyboardLayout::French.code_for('1'), Some(2));
        assert_eq!(KeyboardLayout::Russian.code_for('0'), Some(11));
        assert_eq!(KeyboardLayout::Us.code_for('+'), Some(13));
        assert_eq!(KeyboardLayout::Us.code_for('€'), None);
    }

    #[test]
    fn the_named_keys_have_the_codes_of_evdev() {
        assert_eq!(named_code(Named::Enter), 28);
        assert_eq!(named_code(Named::F(1)), 59);
        assert_eq!(named_code(Named::F(11)), 87);
        assert_eq!(named_code(Named::F(13)), 183);
        assert_eq!(named_code(Named::F(30)), 0);
    }
}
