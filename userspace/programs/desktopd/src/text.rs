// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Text as the person's language orders it, and as a search sees it.
//!
//! The order is ICU4X's collator's. The search's folding takes away what
//! ICU's primary strength does not tell apart: case, the accents of Latin,
//! Greek and Cyrillic, the marks of kana, and width and other
//! compatibility forms. An accented letter that some languages count as one
//! of their own ("ö" in Swedish) folds too, so that a search finds it with
//! or without the mark.

use std::sync::Arc;

use dukui::Text;
use icu_casemap::CaseMapperBorrowed;
use icu_collator::options::CollatorOptions;
use icu_collator::{CollatorBorrowed, CollatorPreferences};
use icu_locale_core::Locale;
use icu_normalizer::DecomposingNormalizerBorrowed;
use icu_properties::props::{Diacritic, GeneralCategory, Script};
use icu_properties::{CodePointMapData, CodePointSetData};

/// `text` in English for the system log, without the marks around what
/// stands in it that keep a line's direction on the screen.
#[must_use]
pub fn english(text: &Text) -> String {
    text.in_english().replace(['\u{2068}', '\u{2069}'], "")
}

/// The person's language, for ordering and folding.
#[derive(Clone, Debug)]
pub struct Language {
    /// ICU4X's collator, which is missing only if its data is.
    collator: Option<Arc<CollatorBorrowed<'static>>>,
    /// Whether "I" and "i" are the capitals of two letters, as in Turkish.
    turkic: bool,
}

impl Language {
    /// The language `tag`, such as `de-DE`; the root order for one that does
    /// not read.
    #[must_use]
    pub fn new(tag: &str) -> Language {
        let locale = Locale::try_from_str(tag).unwrap_or(Locale::UNKNOWN);
        let turkic = matches!(locale.id.language.as_str(), "tr" | "az");
        let preferences = CollatorPreferences::from(&locale);
        let collator =
            CollatorBorrowed::try_new(preferences, CollatorOptions::default()).ok().map(Arc::new);
        Language { collator, turkic }
    }

    /// The place of `text` in the language's order, as bytes that compare in
    /// that order.
    #[must_use]
    pub fn sort_key(&self, text: &str) -> Vec<u8> {
        let mut key = Vec::new();
        match &self.collator {
            Some(collator) => {
                let Ok(()) = collator.write_sort_key_to(text, &mut key);
            }
            None => key.extend_from_slice(text.as_bytes()),
        }
        key
    }

    /// The heading `name` stands under in "All apps": its first letter as a
    /// search folds it, in capitals, or "#" for a digit or a sign. ICU4X's
    /// data has no index characters, so there is no letter that a language
    /// counts apart, such as "Ö" in Swedish.
    pub(crate) fn heading(&self, name: &str) -> char {
        let mut first = None;
        for letter in name.chars() {
            self.fold(letter, &mut |folded| {
                first.get_or_insert(folded);
            });
            if first.is_some() {
                break;
            }
        }
        match first {
            Some('i') if self.turkic => 'İ',
            Some(letter) if letter.is_alphabetic() => {
                letter.to_uppercase().next().unwrap_or(letter)
            }
            _ => '#',
        }
    }

    /// `name` as a search folds it, without its spaces: two names that are
    /// one so look alike.
    pub(crate) fn plain(&self, name: &str) -> String {
        let mut plain = String::with_capacity(name.len());
        for letter in name.chars().filter(|letter| !letter.is_whitespace()) {
            self.fold(letter, &mut |folded| plain.push(folded));
        }
        plain
    }

    /// Gives `push` the letters `letter` is to a search: none for a mark it
    /// takes away, and several for one such as "ß".
    pub(crate) fn fold(&self, letter: char, push: &mut impl FnMut(char)) {
        if self.turkic && matches!(letter, 'I' | 'İ') {
            push(if letter == 'I' { 'ı' } else { 'i' });
            return;
        }
        if letter.is_ascii() {
            push(letter.to_ascii_lowercase());
            return;
        }
        let apart = DecomposingNormalizerBorrowed::new_nfkd();
        let case = CaseMapperBorrowed::new();
        let mut buffer = [0; 4];
        let folded = case.fold_string(letter.encode_utf8(&mut buffer)).into_owned();
        for part in apart.normalize_iter(folded.chars()).filter(|&part| !is_diacritic(part)) {
            // Letters with a stroke have no decomposition, and are the
            // letter under it at primary strength.
            push(match part {
                'ø' => 'o',
                'ł' => 'l',
                'đ' => 'd',
                // A compatibility form can give a capital.
                _ => part.to_lowercase().next().unwrap_or(part),
            });
        }
    }
}

/// Whether `letter` is a diacritic of the Latin, Greek or Cyrillic scripts,
/// or one that any script shares (the combining accents). The marks of
/// other scripts belong to their words.
fn is_diacritic(letter: char) -> bool {
    let category = CodePointMapData::<GeneralCategory>::new().get(letter);
    matches!(category, GeneralCategory::NonspacingMark | GeneralCategory::EnclosingMark)
        && CodePointSetData::new::<Diacritic>().contains(letter)
        && matches!(
            CodePointMapData::<Script>::new().get(letter),
            Script::Inherited | Script::Latin | Script::Greek | Script::Cyrillic
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded(language: &Language, text: &str) -> String {
        let mut out = String::new();
        for letter in text.chars() {
            language.fold(letter, &mut |c| out.push(c));
        }
        out
    }

    #[test]
    fn case_accents_and_width_fold_away() {
        let english = Language::new("en");
        for (text, as_searched) in [
            ("Éditeur", "editeur"),
            ("E\u{301}DITEUR", "editeur"),
            ("Ｔｅｒｍ１", "term1"),
            ("Straße", "strasse"),
            ("Øre Łódź", "ore lodz"),
            ("ΟΔΌΣ", "οδοσ"),
            ("ﬁles", "files"),
        ] {
            assert_eq!(folded(&english, text), as_searched, "{text}");
        }
        assert_eq!(folded(&Language::new("tr"), "Iİ"), "ıi");
    }

    #[test]
    fn the_order_is_the_persons_languages() {
        let (german, swedish) = (Language::new("de"), Language::new("sv"));
        assert!(german.sort_key("Äpple") < german.sort_key("Zebra"));
        assert!(swedish.sort_key("Äpple") > swedish.sort_key("Zebra"));
        assert!(Language::new("!").sort_key("a") < Language::new("!").sort_key("B"));
    }
}
