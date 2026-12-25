// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The test languages `en-XA` and `ar-XB` (sections 14.5 and 23.3 of the
//! design).
//!
//! Both read the English the program carries and change its words as Fluent
//! hands them over, so a placeable's value, an argument or a number, stays
//! as it is. `en-XA` accents the letters and makes each stretch of words
//! about 40 percent longer, which shows text that does not fit and text that
//! was never translated, since that stays plain. `ar-XB` forces the English
//! to run from the right, which shows a layout that does not mirror. Neither
//! is a language a person can choose: a test or a golden image sets it.

use std::borrow::Cow;

use unic_langid::LanguageIdentifier;

/// How much longer `en-XA` makes a stretch of words: two letters in five.
const LENGTHENING_NUMERATOR: usize = 2;
const LENGTHENING_DENOMINATOR: usize = 5;

/// The mark that lengthens a stretch of words.
const PADDING: char = '~';

/// Right-to-left override and pop directional formatting: the English
/// between them runs right to left.
const OVERRIDE_RIGHT_TO_LEFT: char = '\u{202e}';
const POP_DIRECTION: char = '\u{202c}';

/// What changes the words of `language`, if it is a test language.
pub(crate) fn transform(language: &LanguageIdentifier) -> Option<fn(&str) -> Cow<'_, str>> {
    match (
        language.language.as_str(),
        language.region.as_ref().map(unic_langid::subtags::Region::as_str),
    ) {
        ("en", Some("XA")) => Some(accented),
        ("ar", Some("XB")) => Some(mirrored),
        _ => None,
    }
}

/// Whether `language` is one of the test languages, whose numbers and dates
/// are American English's.
pub(crate) fn is_test_language(language: &LanguageIdentifier) -> bool {
    transform(language).is_some()
}

/// `words` with accented letters, followed by padding that makes them 40
/// percent longer.
fn accented(words: &str) -> Cow<'_, str> {
    let letters = words.chars().filter(|letter| letter.is_alphabetic()).count();
    if letters == 0 {
        return Cow::Borrowed(words);
    }
    let padding = (letters * LENGTHENING_NUMERATOR).div_ceil(LENGTHENING_DENOMINATOR);
    let mut shown: String = words.chars().map(accent).collect();
    // The padding follows the last letter, before the spaces that join the
    // words to the placeable after them.
    let end = shown.trim_end().len();
    shown.insert_str(end, &PADDING.to_string().repeat(padding));
    Cow::Owned(shown)
}

/// The letter that looks like `letter` and has a mark, or `letter`.
fn accent(letter: char) -> char {
    const PLAIN: &str = "AEIOUYaeiouycCnNsSzZ";
    const ACCENTED: &str = "ÅÉÎÕÛÝåéîõûýçÇñÑšŠžŽ";
    PLAIN
        .chars()
        .position(|plain| plain == letter)
        .and_then(|at| ACCENTED.chars().nth(at))
        .unwrap_or(letter)
}

/// `words` forced to run right to left.
fn mirrored(words: &str) -> Cow<'_, str> {
    if words.trim().is_empty() {
        return Cow::Borrowed(words);
    }
    Cow::Owned(format!("{OVERRIDE_RIGHT_TO_LEFT}{words}{POP_DIRECTION}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Catalog, Translations};

    fn language(tag: &str) -> LanguageIdentifier {
        tag.parse().expect("a language tag")
    }

    #[test]
    fn only_the_two_test_languages_have_a_transform() {
        assert!(transform(&language("en-XA")).is_some());
        assert!(transform(&language("ar-XB")).is_some());
        for tag in ["en-US", "en", "ar", "ar-EG", "de-XA", "en-XB"] {
            assert!(transform(&language(tag)).is_none(), "{tag}");
        }
    }

    #[test]
    fn en_xa_accents_the_letters_and_lengthens_a_stretch_of_words_by_two_letters_in_five() {
        assert_eq!(accented("Save"), "Šåvé~~");
        assert_eq!(accented("Save all notes"), "Šåvé åll ñõtéš~~~~~");
        assert_eq!(accented("Open file "), "Õpéñ fîlé~~~~ ");
    }

    #[test]
    fn en_xa_leaves_a_stretch_with_no_letters_as_it_is() {
        assert_eq!(accented(" "), " ");
        assert_eq!(accented(": "), ": ");
        assert_eq!(accented(""), "");
    }

    #[test]
    fn ar_xb_forces_words_to_run_right_to_left_and_leaves_spaces_alone() {
        assert_eq!(mirrored("Save"), "\u{202e}Save\u{202c}");
        assert_eq!(mirrored("  "), "  ");
    }

    fn show(tag: &str, ftl: &'static str) -> String {
        let text = crate::Text::message_in("save", ftl).arg("name", "Ann").arg("count", 1234);
        Translations::new(&[tag], &Catalog::new()).format(&text)
    }

    #[test]
    fn en_xa_transforms_the_words_of_a_message_and_not_what_it_is_given() {
        assert_eq!(show("en-XA", "save = Save { $name }\n"), "Šåvé~~ \u{2068}Ann\u{2069}");
    }

    #[test]
    fn en_xa_still_writes_numbers_in_american_english() {
        assert_eq!(show("en-XA", "save = { $count } notes\n"), "\u{2068}1,234\u{2069} ñõtéš~~");
    }

    #[test]
    fn the_words_are_transformed_wherever_numbers_are_written_as_in_another_region() {
        let formats = Some(language("de-DE"));
        let shown = Translations::formatted_in(&["en-XA"], formats, &Catalog::new());
        let text = crate::Text::message_in("save", "save = { $count } notes\n").arg("count", 1234);
        assert_eq!(shown.format(&text), "\u{2068}1.234\u{2069} ñõtéš~~");
        // DukUI's own words are too.
        let own = shown.format(&crate::Text::message("dukui-notice-seen"));
        assert!(own.contains('~'), "{own}");
    }

    #[test]
    fn ar_xb_wraps_the_words_of_a_message_to_run_right_to_left() {
        assert_eq!(
            show("ar-XB", "save = Save { $name }\n"),
            "\u{202e}Save \u{202c}\u{2068}Ann\u{2069}"
        );
    }

    #[test]
    fn ar_xb_is_a_right_to_left_language_and_en_xa_a_left_to_right_one() {
        let right_to_left = Translations::new(&["ar-XB"], &Catalog::new());
        assert_eq!(right_to_left.direction(), crate::window_tree::env::Direction::RightToLeft);
        let left_to_right = Translations::new(&["en-XA"], &Catalog::new());
        assert_eq!(left_to_right.direction(), crate::window_tree::env::Direction::LeftToRight);
    }

    #[test]
    fn other_languages_are_not_transformed() {
        assert_eq!(show("en-US", "save = Save { $name }\n"), "Save \u{2068}Ann\u{2069}");
    }
}
