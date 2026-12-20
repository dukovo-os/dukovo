// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The language of a bundle as ICU4X names it, and the error its
//! formatters share when a language has no data.

use std::cell::RefCell;

use icu_locale_core::Locale;
use unic_langid::LanguageIdentifier;

use crate::i18n::pseudo;

/// ICU4X has no data it can use for a language. Compiled data falls back to
/// the root locale, so this does not happen with a locale that parses; it is
/// what a formatter's `construct` reports for one that does not.
#[derive(Debug)]
pub(crate) struct NoData;

/// `language` as ICU4X reads it. The test languages write numbers and dates
/// as American English does, and a tag Fluent accepted and ICU4X refuses
/// gives the root locale, whose formatting is the language-neutral one.
pub(crate) fn locale_of(language: &LanguageIdentifier) -> Locale {
    if pseudo::is_test_language(language) {
        return Locale::try_from_str("en-US").unwrap_or(Locale::UNKNOWN);
    }
    language.to_string().parse().unwrap_or(Locale::UNKNOWN)
}

thread_local! {
    /// The locale the formatters of the message being formatted write in,
    /// when it is not the language of the bundle's messages.
    static WRITTEN_IN: RefCell<Option<LanguageIdentifier>> = const { RefCell::new(None) };
}

/// Runs `format` with the number, date and list formatters writing in
/// `locale`. A bundle's own locale decides plural forms, so Fluent's
/// formatting hooks, which see only that locale, read this one instead.
pub(crate) fn written_in<R>(locale: &LanguageIdentifier, format: impl FnOnce() -> R) -> R {
    let before = WRITTEN_IN.replace(Some(locale.clone()));
    let result = format();
    WRITTEN_IN.set(before);
    result
}

/// The locale a formatter of the bundle in `language` writes in: the one
/// [`written_in`] names, or else `language`.
pub(crate) fn writing(language: LanguageIdentifier) -> LanguageIdentifier {
    WRITTEN_IN.with_borrow(Clone::clone).unwrap_or(language)
}
