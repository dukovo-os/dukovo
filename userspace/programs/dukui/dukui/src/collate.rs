// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Comparing and searching text as the person's language reads it (section
//! 14.3 of the design).
//!
//! [`compare`] and [`SortKey`] order text by the person's language, through
//! ICU4X's collator: "ä" sorts with "a" in German and after "z" in Swedish,
//! and "10" sorts as the letters it is made of. [`fold`] is what
//! `text::contains` matches by: composed, case folded, and accents dropped
//! except where the language counts a letter with a mark as a letter of
//! its own.

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;

use icu_casemap::CaseMapperBorrowed;
use icu_collator::options::CollatorOptions;
use icu_collator::{CollatorBorrowed, CollatorPreferences};
use icu_normalizer::{ComposingNormalizerBorrowed, DecomposingNormalizerBorrowed};
use icu_properties::props::{Diacritic, GeneralCategory, Script};
use icu_properties::{CodePointMapData, CodePointSetData};
use unic_langid::LanguageIdentifier;

use crate::format::locale_of;
use crate::i18n;

thread_local! {
    /// The collators made so far, by language: making one reads the
    /// language's tailoring, which a sort asks for at every comparison.
    static COLLATORS: RefCell<HashMap<LanguageIdentifier, Rc<CollatorBorrowed<'static>>>> =
        RefCell::new(HashMap::new());
}

/// The collator of `language`, which is the root collator where ICU4X has
/// no tailoring for it.
fn collator(language: &LanguageIdentifier) -> Option<Rc<CollatorBorrowed<'static>>> {
    COLLATORS.with_borrow_mut(|made| {
        if let Some(collator) = made.get(language) {
            return Some(Rc::clone(collator));
        }
        let preferences = CollatorPreferences::from(&locale_of(language));
        let collator =
            Rc::new(CollatorBorrowed::try_new(preferences, CollatorOptions::default()).ok()?);
        made.insert(language.clone(), Rc::clone(&collator));
        Some(collator)
    })
}

/// How `first` and `second` sort in the person's language: the order a
/// list of names or titles has for them. Text that differs only in case or
/// accents sorts apart, and equal only when it is the same text.
#[must_use]
pub fn compare(first: &str, second: &str) -> Ordering {
    match collator(&i18n::locale()) {
        Some(collator) => collator.compare(first, second),
        None => first.cmp(second),
    }
}

/// A text's place in the person's language's order, as bytes that compare
/// in that order: for sorting a long list by the same text again and
/// again, or keeping an index, where [`compare`] would redo its work at
/// every comparison. A key is for the language it was made in; keys of
/// another language are not comparable with it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SortKey(Vec<u8>);

impl SortKey {
    /// The key of `text` in the person's language.
    #[must_use]
    pub fn of(text: &str) -> SortKey {
        let mut key = Vec::new();
        if let Some(collator) = collator(&i18n::locale()) {
            let Ok(()) = collator.write_sort_key_to(text, &mut key);
        } else {
            key.extend_from_slice(text.as_bytes());
        }
        SortKey(key)
    }
}

/// The letters with a mark that `language` counts as letters of their own,
/// which a search keeps: a Swede does not find "ö" by typing "o".
fn letters_with_marks(language: &LanguageIdentifier) -> &'static str {
    match language.language.as_str() {
        "sv" | "fi" => "åäö",
        "da" | "nb" | "nn" | "no" => "å",
        "tr" | "az" => "çğöşü",
        "de" | "et" | "hu" | "is" | "fo" => "",
        "cs" | "sk" => "áéíóúýčďěňřšťůž",
        "pl" => "ąćęńóśźż",
        "ro" => "ăâîșț",
        "vi" => "ăâêôơư",
        _ => "",
    }
}

/// `text` as a search sees it in `language`: composed, case folded, with
/// the diacritics that are no letter's own taken off. Text that differs
/// only in how it is encoded folds the same, and a mark that is part of a
/// word (an Indic vowel sign, a Hebrew point, a Thai tone mark) stays.
pub(crate) fn fold(text: &str, language: &LanguageIdentifier) -> String {
    let case = CaseMapperBorrowed::new();
    let composed = ComposingNormalizerBorrowed::new_nfc().normalize(text);
    let folded = if matches!(language.language.as_str(), "tr" | "az") {
        case.fold_turkic_string(&composed)
    } else {
        case.fold_string(&composed)
    };
    let folded = ComposingNormalizerBorrowed::new_nfc().normalize(&folded);
    let own: Vec<(char, Vec<char>)> =
        letters_with_marks(language).chars().map(|letter| (letter, taken_apart(letter))).collect();
    let mut shown = String::with_capacity(folded.len());
    for letter in folded.chars() {
        if letter.is_ascii() {
            shown.push(letter);
        } else {
            push_folded(letter, &own, &mut shown);
        }
    }
    shown
}

/// `letter` taken apart into its base and its marks.
fn taken_apart(letter: char) -> Vec<char> {
    DecomposingNormalizerBorrowed::new_nfd().normalize(&letter.to_string()).chars().collect()
}

/// Appends `letter` without its diacritics. A letter that carries the
/// marks of one of the language's own letters (the tone-marked "ấ" over
/// the Vietnamese "â") keeps that letter, and loses only the other marks.
fn push_folded(letter: char, own: &[(char, Vec<char>)], into: &mut String) {
    let parts = taken_apart(letter);
    let Some((base, marks)) = parts.split_first() else { return };
    let kept = own
        .iter()
        .filter(|(_, own_parts)| {
            own_parts.first() == Some(base) && own_parts[1..].iter().all(|m| marks.contains(m))
        })
        .max_by_key(|(_, own_parts)| own_parts.len());
    if let Some((own_letter, _)) = kept {
        into.push(*own_letter);
        return;
    }
    into.extend(parts.iter().filter(|&&part| !is_diacritic(part)));
}

/// Whether `letter` is a diacritic of the Latin, Greek or Cyrillic
/// scripts, or one that any script shares (the combining accents), which a
/// search takes off. The marks of other scripts belong to their words.
fn is_diacritic(letter: char) -> bool {
    let category = CodePointMapData::<GeneralCategory>::new().get(letter);
    matches!(category, GeneralCategory::NonspacingMark | GeneralCategory::EnclosingMark)
        && CodePointSetData::new::<Diacritic>().contains(letter)
        && matches!(
            CodePointMapData::<Script>::new().get(letter),
            Script::Inherited | Script::Latin | Script::Greek | Script::Cyrillic
        )
}

/// Whether `letter` is a mark that goes on the letter before it.
pub(crate) fn is_mark(letter: char) -> bool {
    matches!(
        CodePointMapData::<GeneralCategory>::new().get(letter),
        GeneralCategory::NonspacingMark
            | GeneralCategory::SpacingMark
            | GeneralCategory::EnclosingMark
    )
}

#[cfg(test)]
mod tests;
