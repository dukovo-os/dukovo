// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words a game's loop writes, on the render thread.
//!
//! The windows' [`Translations`] stay on the UI thread, as what they are made
//! of can't be shared. [`Words`] is what can: the person's languages, and the
//! app's messages. The render thread makes translations of its own from it
//! when a loop first asks for words, and again when the person takes another
//! language. When a loop writes English to a person who reads another
//! language, look at whether the app's bundle has it.

use std::cell::RefCell;
use std::sync::Arc;

use unic_langid::LanguageIdentifier;

use super::pieces::{current, without_isolates};
use super::{Catalog, Translations};
use crate::Text;

/// The languages and the messages of an app's windows.
#[derive(Clone, Debug)]
pub(crate) struct Words {
    languages: Vec<LanguageIdentifier>,
    formats: Option<LanguageIdentifier>,
    catalog: Arc<Catalog>,
}

/// An app reads its messages once, so no two catalogs are compared.
impl PartialEq for Words {
    fn eq(&self, other: &Words) -> bool {
        self.languages == other.languages
            && self.formats == other.formats
            && Arc::ptr_eq(&self.catalog, &other.catalog)
    }
}

impl Words {
    /// Those of the windows of this thread's app.
    pub(crate) fn of_windows() -> Words {
        let (translations, catalog) = current();
        let (languages, formats) = (translations.languages(), translations.formats());
        Words { languages: languages.to_vec(), formats: formats.cloned(), catalog }
    }

    /// What `text` says in the person's language, on whichever thread asks.
    pub(crate) fn of(&self, text: &Text) -> String {
        thread_local! {
            /// The translations made last here, and what they are made of.
            static MADE: RefCell<Option<(Words, Translations)>> = const { RefCell::new(None) };
        }
        MADE.with_borrow_mut(|made| {
            let made = match made {
                Some(made) if made.0 == *self => made,
                other => other.insert((self.clone(), self.translations())),
            };
            without_isolates(&made.1.format(text))
        })
    }

    fn translations(&self) -> Translations {
        let languages: Vec<String> = self.languages.iter().map(ToString::to_string).collect();
        let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
        Translations::formatted_in(&languages, self.formats.clone(), &self.catalog)
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::format;
    use crate::i18n::pieces::set_current;

    /// Has the windows of this thread read in `languages`, with numbers as
    /// `formats` has them.
    fn windows_in(languages: &[&str], formats: Option<&str>) -> Words {
        let mut catalog = Catalog::new();
        catalog.add("de", "points = { $points } Punkte");
        catalog.add("en", "points = { $points } points");
        let formats = formats.map(|tag| tag.parse().expect("it is a language"));
        let read = Translations::formatted_in(languages, formats, &catalog);
        set_current(Rc::new(read), Arc::new(catalog));
        Words::of_windows()
    }

    fn points(points: u32) -> Text {
        Text::message("points").arg("points", format::number(points))
    }

    #[test]
    fn another_thread_has_the_words_and_the_numbers_of_the_windows() {
        let german = windows_in(&["de", "en"], None);
        let swiss = windows_in(&["de", "en"], Some("de-CH"));
        let english = windows_in(&["en"], None);
        assert!(german != swiss && german != english);
        let elsewhere = std::thread::spawn(move || {
            [&german, &swiss, &english, &german].map(|words| words.of(&points(12_345)))
        });
        let said = elsewhere.join().expect("it speaks");
        assert_eq!(said, ["12.345 Punkte", "12'345 Punkte", "12,345 points", "12.345 Punkte"]);
    }
}
