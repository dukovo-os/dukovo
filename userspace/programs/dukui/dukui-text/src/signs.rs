// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The characters of a text that are of no script: emoji, arrows, signs of
//! mathematics, shapes and marks. The face around them often lacks them, and
//! no script says which other face to take ([`crate::fonts`] does, ADR 1314).
//!
//! An emoji is one or more characters that are drawn as one picture: a flag
//! is two letters, a family three people and the joiners between them, a
//! keycap a digit and a frame, and a skin's color a character of its own.
//! They are found by the grammar of Unicode's UTS 51, section 1.4.9. Whether
//! one is drawn in colors or as a letter is Unicode's `Emoji_Presentation`,
//! which U+FE0F and U+FE0E after it overrule: ❤ is a letter, and ❤ with
//! U+FE0F is a picture.
//!
//! When an emoji is drawn as several, or in one color, look at what
//! [`Signs::of`] finds in the text, and then at whether the font has a
//! ligature of those characters.

use std::collections::BTreeSet;
use std::ops::Range;

use icu_properties::props::{Emoji, EmojiModifier, EmojiPresentation, RegionalIndicator, Script};
use icu_properties::{CodePointMapData, CodePointSetData};

/// The character before it is a letter of the text's color.
const AS_TEXT: char = '\u{FE0E}';
/// The character before it is a picture in colors.
const AS_EMOJI: char = '\u{FE0F}';
/// The frame of a key, round the digit, `#` or `*` before it.
const KEYCAP: char = '\u{20E3}';
const JOINER: char = '\u{200D}';
/// The letters a flag of a region is spelled in, and their end.
const TAGS: std::ops::RangeInclusive<char> = '\u{E0020}'..='\u{E007F}';

/// What is of no script in a text.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Signs {
    /// The characters drawn as letters are, in the text's color.
    pub(crate) plain: BTreeSet<char>,
    /// Each emoji drawn in colors, in the text's order.
    pub(crate) emoji: Vec<Range<usize>>,
}

impl Signs {
    /// The signs of `text`, but for those of ASCII, which every face has.
    pub(crate) fn of(text: &str) -> Signs {
        let mut signs = Signs::default();
        if text.is_ascii() {
            return signs;
        }
        let script = CodePointMapData::<Script>::new();
        let mut at = 0;
        while let Some(character) = text[at..].chars().next() {
            let (length, in_colors) =
                emoji_at(&text[at..]).unwrap_or((character.len_utf8(), false));
            if in_colors {
                signs.emoji.push(at..at + length);
            } else if !character.is_ascii()
                && matches!(script.get(character), Script::Common | Script::Unknown)
            {
                signs.plain.insert(character);
            }
            at += length;
        }
        signs
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.plain.is_empty() && self.emoji.is_empty()
    }
}

/// The bytes of the emoji that `text` starts with, and whether it is drawn in
/// colors. A digit alone is one, by Unicode, that is not.
fn emoji_at(text: &str) -> Option<(usize, bool)> {
    let (mut length, mut in_colors) = element_at(text)?;
    // Joined with others it is one picture, which a digit never is.
    while !text.starts_with(|first: char| first.is_ascii())
        && let Some(rest) = text[length..].strip_prefix(JOINER)
        && !rest.starts_with(|first: char| first.is_ascii())
        && let Some((more, _)) = element_at(rest)
    {
        length += JOINER.len_utf8() + more;
        in_colors = true;
    }
    Some((length, in_colors))
}

/// The same of one part of an emoji that joiners hold together.
fn element_at(text: &str) -> Option<(usize, bool)> {
    let region = CodePointSetData::new::<RegionalIndicator>();
    let first = text.chars().next()?;
    let length = first.len_utf8();
    let rest = &text[length..];
    let next = rest.chars().next();
    if region.contains(first) {
        let second = next.filter(|&next| region.contains(next)).map_or(0, char::len_utf8);
        return Some((length + second, true));
    }
    if !CodePointSetData::new::<Emoji>().contains(first) {
        return None;
    }
    let of_its_own = CodePointSetData::new::<EmojiPresentation>().contains(first);
    let Some(next) = next else { return Some((length, of_its_own)) };
    let two = length + next.len_utf8();
    Some(match next {
        AS_TEXT => (two, false),
        AS_EMOJI if text[two..].starts_with(KEYCAP) => (two + KEYCAP.len_utf8(), true),
        // A digit is a picture on a key alone.
        AS_EMOJI => (two, !first.is_ascii()),
        KEYCAP if first.is_ascii() => (two, true),
        next if CodePointSetData::new::<EmojiModifier>().contains(next) => (two, !first.is_ascii()),
        next if TAGS.contains(&next) => {
            let tags = rest.chars().take_while(|tag| TAGS.contains(tag));
            (length + tags.map(char::len_utf8).sum::<usize>(), !first.is_ascii())
        }
        _ => (length, of_its_own),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The emoji of `text` drawn in colors, and its other signs.
    fn found(text: &str) -> (Vec<&str>, String) {
        let signs = Signs::of(text);
        (signs.emoji.into_iter().map(|at| &text[at]).collect(), signs.plain.into_iter().collect())
    }

    #[test]
    fn letters_digits_and_ascii_are_no_signs() {
        assert!(Signs::of("Plain 12 #*").is_empty());
        assert!(Signs::of("Ünïcode, \u{645}\u{631}\u{62d}\u{628}\u{627} 漢字 a\u{301}").is_empty());
    }

    #[test]
    fn an_emoji_is_one_with_its_skin_its_family_its_flag_or_its_key() {
        let one = [
            "😀",
            "👍\u{1F3FD}",
            "👨\u{200D}👩\u{200D}👧",
            "👩\u{1F3FD}\u{200D}🚀",
            "🏳\u{FE0F}\u{200D}🌈",
            "👩\u{200D}\u{2764}\u{FE0F}\u{200D}👨",
            "🇩🇪",
            // The flag of Scotland is spelled in tags.
            "🏴\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}",
            "1\u{FE0F}\u{20E3}",
            "#\u{20E3}",
            "\u{2764}\u{FE0F}",
        ];
        for emoji in one {
            assert_eq!(found(&format!("a{emoji}b")), (vec![emoji], String::new()), "{emoji:?}");
        }
        assert_eq!(found(&one.concat()).0, one);
    }

    #[test]
    fn unicode_says_what_is_a_letter_and_a_selector_overrules_it() {
        assert_eq!(found("\u{2764}"), (vec![], "\u{2764}".into()));
        assert_eq!(found("\u{2764}\u{FE0E}"), (vec![], "\u{2764}".into()));
        assert_eq!(found("😀\u{FE0E}"), (vec![], "😀".into()));
        assert_eq!(found("© →\u{FE0F}"), (vec![], "©→".into()), "an arrow has no picture");
    }

    #[test]
    fn what_is_half_an_emoji_is_taken_as_far_as_it_goes() {
        assert_eq!(found("🇩🇪🇯").0, ["🇩🇪", "🇯"]);
        assert_eq!(found("👨\u{200D}").0, ["👨"]);
        assert_eq!(found("👨\u{200D}1\u{FE0F}").0, ["👨"]);
        assert_eq!(found("1\u{FE0F} 2\u{1F3FD} 3\u{200D}😀").0, ["😀"]);
        assert_eq!(found("\u{1F3FD}\u{FE0F}").0, ["\u{1F3FD}\u{FE0F}"]);
    }
}
