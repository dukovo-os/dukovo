// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program chose, made fit to stand among the system's words.
//!
//! Nothing is left out: a character a person cannot see is written as the
//! escape a programmer reads (`\u{200b}`), so that a value holds nothing
//! its card does not show, and no name reorders, hides or imitates the
//! card's own words. A few such characters have their use in what people
//! write, as in an emoji of several parts or a Persian word, and stay
//! where they have it. Which characters those are is
//! [`manifest::unseen`]'s rule, which a bundle's manifest is held to too.

use manifest::unseen::has_use;
pub use manifest::unseen::shown_as_is;

/// `text` on one line, as a card shows it: a line break or a tab is a
/// space, and any other character with no picture of its own is written as
/// its escape, but where it has its use.
pub fn plain(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for (at, character) in text.char_indices() {
        let after = &text[at + character.len_utf8()..];
        if character.is_whitespace() && !shown_as_is(character) {
            shown.push(' ');
        } else if shown_as_is(character) || has_use(&text[..at], character, after) {
            shown.push(character);
        } else {
            shown.extend(character.escape_unicode());
        }
    }
    shown
}

/// `address`, or a part of one, as a card shows it: every character with no
/// picture of its own is written as its escape, and so is every space but
/// the plain one. None has a use in an address, and what reads one leaves
/// out some of them.
pub fn plain_address(address: &str) -> String {
    let mut shown = String::with_capacity(address.len());
    for character in address.chars() {
        if shown_as_is(character) && (character == ' ' || !character.is_whitespace()) {
            shown.push(character);
        } else {
            shown.extend(character.escape_unicode());
        }
    }
    shown
}
