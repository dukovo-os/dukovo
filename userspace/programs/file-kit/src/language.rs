// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The order of names in the person's language, with numbers by their
//! value: "page 2" stands before "page 10".
//!
//! The order is ICU4X's collator's. A sort key is made once for each name,
//! where the folder is read, and compared as bytes from then on: comparing
//! two names with the collator costs many times as much, and a folder of
//! 100,000 files is sorted on a press of a header.

use std::sync::Arc;

use icu_casemap::CaseMapperBorrowed;
use icu_collator::options::CollatorOptions;
use icu_collator::preferences::CollationNumericOrdering;
use icu_collator::{CollatorBorrowed, CollatorPreferences};
use icu_locale_core::Locale;
use icu_normalizer::DecomposingNormalizerBorrowed;
use icu_properties::props::{GeneralCategory, GeneralCategoryGroup};
use icu_properties::{CodePointMapData, CodePointSetData, props::Alphabetic};

/// The person's language, for the order of names and for finding them.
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
        let mut preferences = CollatorPreferences::from(&locale);
        preferences.numeric_ordering = Some(CollationNumericOrdering::True);
        let collator =
            CollatorBorrowed::try_new(preferences, CollatorOptions::default()).ok().map(Arc::new);
        Language { collator, turkic }
    }

    /// The language of this window's person.
    #[must_use]
    pub fn of_person() -> Language {
        Language::new(&dukui::system::locale().to_string())
    }

    /// The place of `name` in the language's order, as bytes that compare in
    /// that order.
    #[must_use]
    pub fn sort_key(&self, name: &str) -> Vec<u8> {
        let mut key = Vec::with_capacity(name.len() * 2);
        match &self.collator {
            Some(collator) => {
                let Ok(()) = collator.write_sort_key_to(name, &mut key);
            }
            None => key.extend_from_slice(name.as_bytes()),
        }
        key
    }

    /// The heading `name` stands under when names are grouped: its first
    /// letter without its marks, in capitals; "0" for a digit and "#" for
    /// anything else. ICU4X's data has no index characters, so a letter that
    /// a language counts apart, such as "Ö" in Swedish, stands under the one
    /// it is made from.
    #[must_use]
    pub fn heading(&self, name: &str) -> char {
        let Some(first) = self.fold(name).chars().next() else { return '#' };
        match first {
            'i' if self.turkic => 'İ',
            '0'..='9' => '0',
            letter if CodePointSetData::new::<Alphabetic>().contains(letter) => {
                letter.to_uppercase().next().unwrap_or(letter)
            }
            _ if first.is_numeric() => '0',
            _ => '#',
        }
    }

    /// `text` as a search sees it: without capitals, the marks on its
    /// letters, and the forms that only look different.
    #[must_use]
    pub fn fold(&self, text: &str) -> String {
        if text.is_ascii() && !self.turkic {
            return text.to_ascii_lowercase();
        }
        let case = CaseMapperBorrowed::new();
        let lower =
            if self.turkic { case.fold_turkic_string(text) } else { case.fold_string(text) };
        let categories = CodePointMapData::<GeneralCategory>::new();
        DecomposingNormalizerBorrowed::new_nfkd()
            .normalize_iter(lower.chars())
            .filter(|&letter| !GeneralCategoryGroup::Mark.contains(categories.get(letter)))
            .collect()
    }
}
