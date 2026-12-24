// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Translations (sections 14.1, 14.2, 14.5 and 9.15 of the design).
//!
//! A [`Text`] holds a message's ID, its arguments and its English entry;
//! [`Translations`] formats it where it is read, in the person's
//! languages. Each message falls back by itself, through the languages the
//! person lists, to the English the program carries, so a half-done
//! translation shows English only where it is missing. A translation may
//! leave out the bundle's English terms (`-brand-name`): each language
//! reads them where it defines none of its own. Bidi isolation stays on,
//! so an argument in another script cannot reorder the sentence around it.
//!
//! The other languages are not in the program: a [`Catalog`] reads them
//! at run time from the app bundle's `i18n/<language>/*.ftl`, and from
//! `libraries/<name>/i18n/<language>/*.ftl` for each library the bundle
//! gathered (section 9.15). The app's messages win over a library's, in
//! every language. DukUI's own messages (`dukui-` IDs) are built in,
//! English only, from `i18n/en-US/dukui.ftl`.

mod check;
mod locale;
pub(crate) mod pieces;
pub(crate) mod pseudo;

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;

use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use fluent_langneg::{NegotiationStrategy, negotiate_languages};
use intl_memoizer::IntlLangMemoizer;
use unic_langid::LanguageIdentifier;

pub use check::{check, check_folder};
pub(crate) use locale::{carry, languages_carried, locale, set_person};

use crate::Text;
use crate::text::{Arg, Parts};
use crate::window_tree::env::Direction;

type Bundle = FluentBundle<FluentResource>;

/// A bundle and the locale its numbers, dates and lists are written in.
/// The bundle's own locale is the language of its messages, which decides
/// their plural forms: an English message says "1 minute" and "21 minutes"
/// for a person who reads Russian.
struct Written {
    words: Bundle,
    shown_in: LanguageIdentifier,
}

/// DukUI's own messages, in English.
const DUKUI_ENGLISH: &str = include_str!("../i18n/en-US/dukui.ftl");

/// The Fluent files of the languages an app's bundle ships.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    /// The app's files by language, each file's text.
    app: BTreeMap<LanguageIdentifier, Vec<String>>,
    /// The libraries' files by language.
    libraries: BTreeMap<LanguageIdentifier, Vec<String>>,
}

impl Catalog {
    /// A catalog with no language but English, which the program carries.
    #[must_use]
    pub fn new() -> Catalog {
        Catalog::default()
    }

    /// Reads a bundle's folders: `i18n/<language>/*.ftl` for the app and
    /// `libraries/<name>/i18n/<language>/*.ftl` for each library. A
    /// folder that is missing is an app with no translations; a folder
    /// whose name is no language, or a file that cannot be read, is left
    /// out.
    #[must_use]
    pub fn read(bundle: &Path) -> Catalog {
        let mut catalog = Catalog::new();
        read_languages(&bundle.join("i18n"), &mut catalog.app);
        let mut libraries: Vec<_> = std::fs::read_dir(bundle.join("libraries"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect();
        libraries.sort();
        for library in libraries {
            read_languages(&library.join("i18n"), &mut catalog.libraries);
        }
        catalog
    }

    /// Adds a file of the app's messages in `language`.
    pub fn add(&mut self, language: &str, ftl: impl Into<String>) {
        if let Ok(language) = language.parse() {
            self.app.entry(language).or_default().push(ftl.into());
        }
    }

    /// Adds a file of a library's messages in `language`.
    pub fn add_library(&mut self, language: &str, ftl: impl Into<String>) {
        if let Ok(language) = language.parse() {
            self.libraries.entry(language).or_default().push(ftl.into());
        }
    }

    pub(crate) fn languages(&self) -> Vec<LanguageIdentifier> {
        let mut all: Vec<LanguageIdentifier> =
            self.app.keys().chain(self.libraries.keys()).cloned().collect();
        all.sort();
        all.dedup();
        all
    }
}

/// Reads each `<root>/<language>/*.ftl` into `into`.
fn read_languages(root: &Path, into: &mut BTreeMap<LanguageIdentifier, Vec<String>>) {
    let mut folders: Vec<_> =
        std::fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path()).collect();
    folders.sort();
    for folder in folders {
        let Some(language): Option<LanguageIdentifier> =
            folder.file_name().and_then(|name| name.to_str()).and_then(|name| name.parse().ok())
        else {
            continue;
        };
        let mut files: Vec<_> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "ftl"))
            .collect();
        files.sort();
        for file in files {
            if let Ok(text) = std::fs::read_to_string(&file) {
                into.entry(language.clone()).or_default().push(text);
            }
        }
    }
}

/// Scripts written from the right, by their ISO 15924 codes in lower case.
const RIGHT_TO_LEFT_SCRIPTS: [&str; 10] =
    ["adlm", "arab", "hebr", "mand", "mend", "nkoo", "rohg", "samr", "syrc", "thaa"];

/// Languages written from the right when their tag names no script: those
/// whose likely script, as CLDR gives it, is one of the scripts above.
const RIGHT_TO_LEFT_LANGUAGES: [&str; 25] = [
    "ar", "arc", "bal", "ckb", "dv", "fa", "glk", "he", "iw", "ji", "ks", "lrc", "mzn", "nqo",
    "pnb", "prs", "ps", "rhg", "sd", "sdh", "skr", "syr", "ug", "ur", "yi",
];

/// Languages whose likely script, as CLDR's likely subtags give it, changes
/// with the region to one that reads the other way: Punjabi in Pakistan is
/// written in Arabic letters, Sindhi in India in Devanagari. Each is the
/// language, the region and the script there.
const REGIONAL_SCRIPTS: [(&str, &str, &str); 18] = [
    ("az", "iq", "arab"),
    ("az", "ir", "arab"),
    ("ha", "cm", "arab"),
    ("ha", "sd", "arab"),
    ("kk", "af", "arab"),
    ("kk", "cn", "arab"),
    ("kk", "ir", "arab"),
    ("kk", "mn", "arab"),
    ("ku", "lb", "arab"),
    ("ky", "cn", "arab"),
    ("man", "gn", "nkoo"),
    ("ms", "cc", "arab"),
    ("pa", "pk", "arab"),
    ("sd", "in", "deva"),
    ("tg", "pk", "arab"),
    ("ug", "kz", "cyrl"),
    ("ug", "mn", "cyrl"),
    ("uz", "af", "arab"),
];

/// Which way the language of the BCP 47 tag `tag` reads: its script's way
/// when the tag names a script, the script its language takes in its
/// region when that differs, else its language's.
fn reads(tag: &str) -> Direction {
    let mut subtags = tag.split(['-', '_']).map(str::to_ascii_lowercase).peekable();
    let language = subtags.next().unwrap_or_default();
    let named = subtags.next_if(|subtag| {
        subtag.len() == 4 && subtag.chars().all(|letter| letter.is_ascii_alphabetic())
    });
    let region = subtags.next_if(|subtag| {
        (subtag.len() == 2 && subtag.chars().all(|letter| letter.is_ascii_alphabetic()))
            || (subtag.len() == 3 && subtag.chars().all(|digit| digit.is_ascii_digit()))
    });
    let regional = region.as_deref().and_then(|region| {
        REGIONAL_SCRIPTS.iter().find(|(known, place, _)| *known == language && *place == region)
    });
    let script = named.as_deref().or(regional.map(|(_, _, script)| *script));
    let right_to_left = match script {
        Some(script) => RIGHT_TO_LEFT_SCRIPTS.contains(&script),
        None => RIGHT_TO_LEFT_LANGUAGES.contains(&language.as_str()),
    };
    if right_to_left { Direction::RightToLeft } else { Direction::LeftToRight }
}

/// The person's languages and the messages of each: formats a [`Text`]
/// where it is read.
pub struct Translations {
    /// The person's languages, in order.
    requested: Vec<LanguageIdentifier>,
    /// The locale whose number and date formats the person chose, when it
    /// is not their first language's.
    formats: Option<LanguageIdentifier>,
    /// A bundle for each language the person lists that the catalog has,
    /// in the person's order.
    bundles: Vec<Written>,
    /// DukUI's own messages in English.
    builtin: Written,
    /// The English entries that `t!` embedded, each as a bundle of its
    /// own, made when first read.
    embedded: RefCell<HashMap<&'static str, Rc<Written>>>,
}

impl fmt::Debug for Translations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Translations").field("languages", &self.requested).finish_non_exhaustive()
    }
}

impl Translations {
    /// Translations into `languages` (BCP 47, most wanted first) from
    /// `catalog`, falling back per message through them to English.
    #[must_use]
    pub fn new(languages: &[&str], catalog: &Catalog) -> Translations {
        Translations::formatted_in(languages, None, catalog)
    }

    /// Translations as [`Translations::new`] makes them, with numbers,
    /// dates and lists written in the locale `formats` names, as the person
    /// chose in Settings, instead of the first language's.
    #[must_use]
    pub(crate) fn formatted_in(
        languages: &[&str],
        formats: Option<LanguageIdentifier>,
        catalog: &Catalog,
    ) -> Translations {
        let requested: Vec<LanguageIdentifier> =
            languages.iter().filter_map(|tag| tag.parse().ok()).collect();
        let available = catalog.languages();
        let negotiated =
            negotiate_languages(&requested, &available, None, NegotiationStrategy::Filtering);
        // A library's files first, so the app's override them.
        let files = |language: &LanguageIdentifier| {
            catalog.libraries.get(language).into_iter().chain(catalog.app.get(language)).flatten()
        };
        let english_terms = terms(files(&english()).map(String::as_str));
        let bundles = negotiated
            .into_iter()
            .map(|language| {
                let files = files(language).map(String::as_str);
                let shown_in = formatting_language(&requested, formats.as_ref(), language);
                let words = bundle(
                    language.clone(),
                    &shown_in,
                    std::iter::once(english_terms.as_str()).chain(files),
                );
                Written { words, shown_in }
            })
            .collect();
        let first = requested.first().cloned().unwrap_or_else(english);
        let shown_in = formats.clone().unwrap_or(first);
        let builtin = Written { words: bundle(english(), &shown_in, [DUKUI_ENGLISH]), shown_in };
        Translations {
            requested,
            formats,
            bundles,
            builtin,
            embedded: RefCell::new(HashMap::new()),
        }
    }

    /// English alone, as the log and an MCP client read.
    #[must_use]
    pub fn english() -> Translations {
        Translations::new(&[], &Catalog::new())
    }

    /// The text as the person reads it.
    #[must_use]
    pub fn format(&self, text: &Text) -> String {
        match text.parts() {
            Parts::Words(words) => words.to_owned(),
            Parts::Message { id, english, args } => {
                self.lookup(id, english, args, None).unwrap_or_else(|| id.to_owned())
            }
        }
    }

    /// The attribute `name` of the message `text` is, formatted with its
    /// arguments, or none when no language has it, English included.
    /// Each attribute falls back by itself.
    #[must_use]
    pub fn attribute(&self, text: &Text, name: &str) -> Option<String> {
        match text.parts() {
            Parts::Words(_) => None,
            Parts::Message { id, english, args } => self.lookup(id, english, args, Some(name)),
        }
    }

    /// Where in `shown`, which is `text` formatted, the texts are that it is
    /// filled in with, in the order they stand there. Fluent puts a mark
    /// around each value (see [`bundle`]); its numbers are left out.
    pub(crate) fn filled_in(&self, text: &Text, shown: &str) -> Vec<Range<usize>> {
        let Parts::Message { args, .. } = text.parts() else { return Vec::new() };
        let texts: Vec<String> = args
            .iter()
            .filter_map(|(_, arg)| match arg {
                Arg::Text(text) => Some(self.format(text)),
                Arg::Integer(_) | Arg::Number(_) => None,
            })
            .collect();
        let mut ranges = Vec::new();
        let (mut depth, mut from) = (0_usize, 0);
        for (at, letter) in shown.char_indices() {
            match letter {
                '\u{2068}' => {
                    if depth == 0 {
                        from = at + letter.len_utf8();
                    }
                    depth += 1;
                }
                '\u{2069}' if depth > 0 => {
                    depth -= 1;
                    if depth == 0 && texts.iter().any(|text| *text == shown[from..at]) {
                        ranges.push(from..at);
                    }
                }
                _ => {}
            }
        }
        ranges
    }

    /// The direction the person's first language reads.
    pub(crate) fn direction(&self) -> Direction {
        self.requested.first().map_or(Direction::LeftToRight, |first| reads(&first.to_string()))
    }

    /// The person's languages, most wanted first.
    #[must_use]
    pub fn languages(&self) -> &[LanguageIdentifier] {
        &self.requested
    }

    fn lookup(
        &self,
        id: &str,
        english: Option<&'static str>,
        args: &[(Cow<'static, str>, Arg)],
        attribute: Option<&str>,
    ) -> Option<String> {
        let mut values = FluentArgs::new();
        for (name, arg) in args {
            let value = match arg {
                Arg::Text(text) => FluentValue::from(self.format(text)),
                Arg::Integer(number) => FluentValue::from(*number),
                Arg::Number(number) => FluentValue::from(*number),
            };
            values.set(name.to_string(), value);
        }
        let embedded = english.map(|source| self.embedded(source));
        let candidates = self
            .bundles
            .iter()
            .map(|written| (written, false))
            .chain(embedded.as_deref().map(|written| (written, true)))
            .chain(std::iter::once((&self.builtin, true)));
        for (written, last) in candidates {
            let bundle = &written.words;
            let Some(message) = bundle.get_message(id) else { continue };
            let pattern = match attribute {
                None => message.value(),
                Some(name) => message.get_attribute(name).map(|attribute| attribute.value()),
            };
            let Some(pattern) = pattern else { continue };
            let mut errors = Vec::new();
            let words = crate::format::written_in(&written.shown_in, || {
                bundle.format_pattern(pattern, Some(&values), &mut errors).into_owned()
            });
            // A translation that cannot be formatted with the arguments
            // the message has (a misspelled one) is passed over for the
            // next language; English is shown as it formats.
            if errors.is_empty() || last {
                return Some(words);
            }
        }
        None
    }

    /// The locale the English messages the program carries are formatted
    /// in: the person's formats or their first language, so a number or a
    /// date in an English fallback still reads as the person writes it.
    fn formatting_language(&self) -> LanguageIdentifier {
        self.formats.clone().or_else(|| self.requested.first().cloned()).unwrap_or_else(english)
    }

    /// The locale the person chose the formats of, if they chose one.
    pub(crate) fn formats(&self) -> Option<&LanguageIdentifier> {
        self.formats.as_ref()
    }

    fn embedded(&self, source: &'static str) -> Rc<Written> {
        Rc::clone(self.embedded.borrow_mut().entry(source).or_insert_with(|| {
            let shown_in = self.formatting_language();
            Rc::new(Written { words: bundle(english(), &shown_in, [source]), shown_in })
        }))
    }
}

/// The language a bundle formats numbers and dates in: the locale the
/// person chose the formats of; else their own tag of the language the
/// translation is in (`de-CH` for a person who asked for it, where the
/// translation is `de`), so a region's separators and calendar are kept.
fn formatting_language(
    requested: &[LanguageIdentifier],
    formats: Option<&LanguageIdentifier>,
    translation: &LanguageIdentifier,
) -> LanguageIdentifier {
    formats
        .or_else(|| requested.iter().find(|tag| tag.language == translation.language))
        .unwrap_or(translation)
        .clone()
}

fn english() -> LanguageIdentifier {
    "en-US".parse().expect("en-US is a language")
}

/// How a bundle prints a number: ICU4X's decimal formatter in the bundle's
/// language, so `{ $count }` and `{ NUMBER($count) }` give the language's
/// digits, grouping and separators.
fn format_value(value: &FluentValue, intls: &IntlLangMemoizer) -> Option<String> {
    match value {
        FluentValue::Number(number) => crate::format::render_number(number, intls),
        _ => None,
    }
}

/// A bundle of messages in `language`, which picks their plural forms,
/// holding `files`, later files over earlier ones, with Fluent's built-in
/// functions (`NUMBER`). A test language `shown_in` changes the words.
fn bundle<'a>(
    language: LanguageIdentifier,
    shown_in: &LanguageIdentifier,
    files: impl IntoIterator<Item = &'a str>,
) -> Bundle {
    let transform = pseudo::transform(shown_in);
    let mut bundle = FluentBundle::new(vec![language]);
    // Arguments go between isolation marks, so a name in Arabic cannot
    // reorder an English sentence (section 43.5).
    bundle.set_use_isolating(true);
    if transform.is_some() {
        bundle.set_transform(transform);
    }
    // A new bundle has no function yet, so no name can clash.
    let _ = bundle.add_builtins();
    let _ = bundle.add_function("DATETIME", crate::format::DATETIME);
    let _ = bundle.add_function("LIST", crate::format::LIST);
    bundle.set_formatter(Some(format_value));
    for file in files {
        // A file with a syntax error keeps the messages that parsed;
        // `i18n::check` reports the error.
        let resource =
            FluentResource::try_new(file.to_owned()).unwrap_or_else(|(resource, _)| resource);
        bundle.add_resource_overriding(resource);
    }
    bundle
}

/// The terms of `files` (`-brand-name = Dukovo`) as one Fluent file, for a
/// translation that defines none of its own to read. A file with a syntax
/// error gives the terms that parsed.
fn terms<'a>(files: impl IntoIterator<Item = &'a str>) -> String {
    let body = files
        .into_iter()
        .flat_map(|file| {
            fluent_syntax::parser::parse(file).unwrap_or_else(|(resource, _)| resource).body
        })
        .filter_map(|entry| match entry {
            fluent_syntax::ast::Entry::Term(term) => {
                Some(fluent_syntax::ast::Entry::Term(fluent_syntax::ast::Term {
                    comment: None,
                    ..term
                }))
            }
            _ => None,
        })
        .collect();
    fluent_syntax::serializer::serialize(&fluent_syntax::ast::Resource { body })
}

#[cfg(test)]
mod tests;
