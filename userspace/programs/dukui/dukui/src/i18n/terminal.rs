// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The words of a program that has no window, such as an app's command in a
//! terminal. A window is told the person's languages by the window server;
//! here they are in the variables that every terminal has.

use std::path::Path;

use super::{Catalog, Translations};
use crate::Text;
use crate::app::bundle_of;

impl Translations {
    /// The words of the person who runs this program, for one with no window,
    /// such as an app's command in a terminal:
    ///
    /// ```no_run
    /// # use dukui::prelude::*;
    /// # use dukui::i18n::Translations;
    /// # fn told(why: &dukui::FileError) {
    /// let words = Translations::of_person();
    /// eprintln!("{}", words.format_plain(&why.reason()));
    /// # }
    /// ```
    ///
    /// The languages are those that the session's variables name, as every
    /// program in a terminal reads them: `LANGUAGE`, and `LC_ALL`,
    /// `LC_MESSAGES` or `LANG`. The messages are those of the bundle the
    /// program is in. Without either it is the English that the program
    /// carries.
    #[must_use]
    pub fn of_person() -> Translations {
        let program = std::env::current_exe().ok();
        let bundle = program.as_deref().and_then(bundle_of);
        Translations::of_session(|name| std::env::var(name).ok(), bundle)
    }

    fn of_session(
        variable: impl Fn(&str) -> Option<String>,
        bundle: Option<&Path>,
    ) -> Translations {
        let languages = languages(variable);
        let languages: Vec<&str> = languages.iter().map(String::as_str).collect();
        Translations::new(&languages, &bundle.map_or_else(Catalog::new, Catalog::read))
    }

    /// The text as [`format`](Translations::format) gives it, without the
    /// marks around each value that keep a name in another script from
    /// reordering the sentence. A window obeys them unseen. Many a terminal
    /// shows them, and a file or a comparison has no use for them.
    #[must_use]
    pub fn format_plain(&self, text: &Text) -> String {
        self.format(text).replace(['\u{2068}', '\u{2069}'], "")
    }
}

/// The person's languages by POSIX's variables, the most wanted first:
/// `LANGUAGE`'s list, else the locale of the messages (`de_DE.UTF-8` is
/// `de-DE`). There are none in the locales `C` and `POSIX`, whatever
/// `LANGUAGE` says.
fn languages(variable: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let set = |name| variable(name).filter(|value| !value.is_empty());
    let name = |locale: &str| {
        let name = locale.split(['.', '@']).next().unwrap_or_default();
        name.replace('_', "-")
    };
    let locale = set("LC_ALL").or_else(|| set("LC_MESSAGES")).or_else(|| set("LANG"));
    let Some(locale) = locale.filter(|locale| !matches!(name(locale).as_str(), "C" | "POSIX"))
    else {
        return Vec::new();
    };
    let listed = set("LANGUAGE").unwrap_or(locale);
    listed.split(':').map(name).filter(|name| !name.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::tests::Folder;

    fn set<'a>(variables: &'a [(&str, &str)]) -> impl Fn(&str) -> Option<String> + 'a {
        |name| {
            let found = variables.iter().find(|variable| variable.0 == name);
            found.map(|variable| variable.1.to_owned())
        }
    }

    #[test]
    fn the_session_s_variables_name_the_languages_as_for_other_programs() {
        let of = |variables: &[(&str, &str)]| languages(set(variables)).join(" ");
        assert_eq!(of(&[]), "");
        assert_eq!(of(&[("LANG", "de_DE.UTF-8")]), "de-DE");
        assert_eq!(of(&[("LANG", "de_DE.UTF-8"), ("LC_MESSAGES", "fr_CA@x")]), "fr-CA");
        assert_eq!(of(&[("LANG", "de_DE"), ("LC_ALL", "sr_RS")]), "sr-RS");
        assert_eq!(of(&[("LANG", "de_DE"), ("LC_ALL", "")]), "de-DE");
        assert_eq!(of(&[("LANG", "de_DE"), ("LANGUAGE", "de_AT:de::en")]), "de-AT de en");
        for none in ["C", "POSIX", "C.UTF-8"] {
            assert_eq!(of(&[("LANG", none), ("LANGUAGE", "de")]), "", "{none}");
        }
    }

    #[test]
    fn a_program_of_a_bundle_speaks_the_languages_that_lie_beside_it() {
        let folder = Folder::new();
        let german = folder.0.join("i18n/de");
        std::fs::create_dir_all(&german).unwrap();
        std::fs::write(german.join("main.ftl"), "hello = Hallo, { $name }\n").unwrap();
        let hello = Text::message_in("hello", "hello = Hello, { $name }\n").arg("name", "Ana");
        let session = [("LANG", "de_DE.UTF-8")];
        let words = Translations::of_session(set(&session), Some(&folder.0));
        assert_eq!(words.format_plain(&hello), "Hallo, Ana");
        assert_eq!(words.format(&hello), "Hallo, \u{2068}Ana\u{2069}");
        let words = Translations::of_session(set(&session), None);
        assert_eq!(words.format_plain(&hello), "Hello, Ana", "in no bundle");
    }
}
