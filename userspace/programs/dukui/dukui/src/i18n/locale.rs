// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's locale as an app reads it: `system::locale()`, and the
//! languages the app's bundle carries, `App::languages()`.
//!
//! The window host tells the languages when the look arrives and each time
//! it changes. A language the person chose for this app alone is the first
//! the look names, because windowd puts it there (`Locale::languages_of`),
//! so it reaches `system::locale()` and rebuilds every component as any
//! change of language does.

use std::cell::RefCell;

use unic_langid::LanguageIdentifier;

use super::{Catalog, english};

#[derive(Default)]
struct Person {
    /// The person's languages for this app, the first preferred.
    languages: Vec<LanguageIdentifier>,
    /// The languages the app's bundle has messages in.
    carried: Vec<LanguageIdentifier>,
}

thread_local! {
    static PERSON: RefCell<Person> = RefCell::new(Person::default());
}

/// Takes the person's languages.
pub(crate) fn set_person(languages: &[LanguageIdentifier]) {
    PERSON.with_borrow_mut(|person| person.languages = languages.to_vec());
}

/// Takes the languages the app's bundle carries.
pub(crate) fn carry(catalog: &Catalog) {
    PERSON.with_borrow_mut(|person| person.carried = catalog.languages());
}

/// The language the person reads this app in (`system::locale()`): their
/// first, which is the one they chose for the app alone if they did, and
/// American English where no language was told.
#[must_use]
pub(crate) fn locale() -> LanguageIdentifier {
    PERSON.with_borrow(|person| person.languages.first().cloned()).unwrap_or_else(english)
}

/// The languages the app has messages in, American English first, which
/// the program carries, then the bundle's folders in order.
#[must_use]
pub(crate) fn languages_carried() -> Vec<LanguageIdentifier> {
    let mut languages = vec![english()];
    PERSON.with_borrow(|person| {
        languages.extend(person.carried.iter().filter(|language| **language != english()).cloned());
    });
    languages
}

#[cfg(test)]
mod tests {
    use super::*;

    fn language(tag: &str) -> LanguageIdentifier {
        tag.parse().expect("a language tag")
    }

    #[test]
    fn the_locale_is_the_first_language_the_person_has() {
        set_person(&[language("de-DE"), language("fr-FR")]);
        assert_eq!(locale(), language("de-DE"));
    }

    #[test]
    fn the_locale_is_american_english_when_no_language_was_told() {
        set_person(&[]);
        assert_eq!(locale(), language("en-US"));
    }

    #[test]
    fn the_languages_an_app_carries_start_with_american_english() {
        let mut catalog = Catalog::new();
        catalog.add("de", "a = A\n");
        catalog.add("en-US", "a = A\n");
        catalog.add("ja", "a = A\n");
        carry(&catalog);
        let carried = languages_carried();
        assert_eq!(carried[0], language("en-US"));
        assert_eq!(carried.len(), 3);
        assert!(carried.contains(&language("de")));
        assert!(carried.contains(&language("ja")));
    }

    #[test]
    fn an_app_with_no_translations_carries_only_american_english() {
        carry(&Catalog::new());
        assert_eq!(languages_carried(), [language("en-US")]);
    }
}
