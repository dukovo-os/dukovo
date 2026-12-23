// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which characters a person does not see in a text a program chose. The
//! cards that ask the person write each as its escape (the `consent`
//! crate), and a bundle's manifest and skills hold none
//! (manifest.json(5)). It is here, the lower of the two crates, so that
//! there is one rule.

use alloc::string::String;

/// The character that has the pictograph before it drawn in color.
const IN_COLOR: char = '\u{fe0f}';
/// The same, drawn as a letter is.
const AS_A_LETTER: char = '\u{fe0e}';
/// Joins what stands before it and after it.
const JOINER: char = '\u{200d}';
/// Keeps apart what would join.
const PARTER: char = '\u{200c}';

/// Whether `character` shows as it is wherever it stands: it is no control,
/// no separator of lines or paragraphs, and none that has no picture of its
/// own, as the marks that turn the direction of text, tags, variation
/// selectors and fillers.
#[must_use]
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

/// Whether `text` holds a character that a person would not see in it where
/// it stands: a control character, a line's end among them, one that turns
/// the direction of the text, one of no width, a variation selector or a
/// tag.
#[must_use]
pub fn hides_characters(text: &str) -> bool {
    hidden(text).next().is_some()
}

/// `text` without the characters that a person would not see in it.
#[must_use]
pub fn seen(text: &str) -> String {
    let mut hidden = hidden(text).peekable();
    let seen = text.char_indices().filter(|(at, _)| hidden.next_if_eq(at).is_none());
    seen.map(|(_, c)| c).collect()
}

/// Where in `text` the characters are that a person would not see in it.
fn hidden(text: &str) -> impl Iterator<Item = usize> + '_ {
    let hides = |&(at, c): &(usize, char)| {
        !shown_as_is(c) && !has_use(&text[..at], c, &text[at + c.len_utf8()..])
    };
    text.char_indices().filter(hides).map(|(at, _)| at)
}

/// Whether `character`, which has no picture of its own, does between
/// `before` and `after` what it is for:
///
/// - U+FE0E and U+FE0F say how the pictograph, the digit, the `#` or the
///   `*` right before them is drawn;
/// - U+200D makes one pictograph of the two it stands between;
/// - U+200C and U+200D say whether the two letters they stand between join,
///   in a script whose letters do.
#[must_use]
pub fn has_use(before: &str, character: char, after: &str) -> bool {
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
