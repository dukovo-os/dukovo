// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a program chose, made fit to stand among the system's words.
//!
//! Nothing is left out: a character a person cannot see is written as the
//! escape a programmer reads (`\u{200b}`), so that a value holds nothing
//! its card does not show, and no name reorders, hides or imitates the
//! card's own words. A few such characters have their use in what people
//! write, as in an emoji of several parts or a Persian word, and stay
//! where they have it ([`has_use`]).

/// The character that has the pictograph before it drawn in color.
const IN_COLOR: char = '\u{fe0f}';
/// The same, drawn as a letter is.
const AS_A_LETTER: char = '\u{fe0e}';
/// Joins what stands before it and after it.
const JOINER: char = '\u{200d}';
/// Keeps apart what would join.
const PARTER: char = '\u{200c}';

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

/// Whether `character` shows as it is wherever it stands: it is no control,
/// no separator of lines or paragraphs, and none that has no picture of its
/// own, as the marks that turn the direction of text, tags, variation
/// selectors and fillers.
pub fn shown_as_is(character: char) -> bool {
    // Unicode's characters of the general category Cf, Format, those of the
    // property Default_Ignorable_Code_Point, the separators of lines and
    // paragraphs, and the letters and signs whose picture is blank.
    let unseen = matches!(
        u32::from(character),
        0xAD | 0x34F
            | 0x600..=0x605
            | 0x61C
            | 0x6DD
            | 0x70F
            | 0x890..=0x891
            | 0x8E2
            | 0x115F..=0x1160
            | 0x17B4..=0x17B5
            | 0x180B..=0x180F
            | 0x200B..=0x200F
            | 0x2028..=0x202E
            | 0x2060..=0x206F
            | 0x2800
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0xFFF0..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x13442
            | 0x16FE4
            | 0x1BCA0..=0x1BCA3
            | 0x1D159
            | 0x1D173..=0x1D17A
            | 0xE0000..=0xE0FFF
    );
    !character.is_control() && !unseen
}

/// Whether `character`, which has no picture of its own, does between
/// `before` and `after` what it is for:
///
/// - U+FE0E and U+FE0F say how the pictograph, the digit, the `#` or the
///   `*` right before them is drawn;
/// - U+200D makes one pictograph of the two it stands between;
/// - U+200C and U+200D say whether the two letters they stand between join,
///   in a script whose letters do.
fn has_use(before: &str, character: char, after: &str) -> bool {
    let (Some(last), next) = (before.chars().next_back(), after.chars().next()) else {
        return false;
    };
    match character {
        IN_COLOR | AS_A_LETTER => {
            last.is_ascii_digit() || matches!(last, '#' | '*') || is_pictograph(last)
        }
        JOINER | PARTER => {
            let Some(next) = next else { return false };
            let letters = joining_script(last).is_some_and(|its| joining_script(next) == Some(its));
            letters || character == JOINER && ends_in_pictograph(before) && is_pictograph(next)
        }
        _ => false,
    }
}

/// Whether `text` ends in a pictograph, which may be said to be drawn in
/// color.
fn ends_in_pictograph(text: &str) -> bool {
    let bare = text.strip_suffix(IN_COLOR).unwrap_or(text);
    bare.chars().next_back().is_some_and(is_pictograph)
}

/// Whether `character` is one of Unicode's pictographs, or stands in a
/// block of them, as the modifiers of a pictograph's skin do.
fn is_pictograph(character: char) -> bool {
    matches!(
        u32::from(character),
        0xA9 | 0xAE
            | 0x203C
            | 0x2049
            | 0x2122
            | 0x2139
            | 0x2190..=0x21FF
            | 0x2300..=0x23FF
            | 0x24C2
            | 0x25A0..=0x27BF
            | 0x2900..=0x297F
            | 0x2B00..=0x2BFF
            | 0x3030
            | 0x303D
            | 0x3297
            | 0x3299
            | 0x1F000..=0x1FAFF
            | 0x1FC00..=0x1FFFD
    )
}

/// The script of `character`, by a number of its own, if it is a letter or
/// a sign on one of a script whose letters join: Arabic, Syriac, or one of
/// the Indic scripts, each of which has a block of 128 characters.
fn joining_script(character: char) -> Option<u32> {
    let code = u32::from(character);
    let script = match code {
        0x600..=0x6FF | 0x750..=0x77F | 0x870..=0x8FF => 0x600,
        0x700..=0x74F | 0x860..=0x86F => 0x700,
        0x900..=0xDFF => code & !0x7F,
        _ => return None,
    };
    // Unicode does not count the nukta and the virama, which stand at one
    // place of each Indic block but the last, as alphabetic.
    let sign = matches!(code, 0x900..=0xD7F if matches!(code & 0x7F, 0x3C | 0x4D)) || code == 0xDCA;
    (shown_as_is(character) && (character.is_alphabetic() || sign)).then_some(script)
}
