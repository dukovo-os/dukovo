// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A person's name in the order and form their culture and the reader's
//! locale use (`format::person_name`, ADR 1090).
//!
//! ICU4X's person name formatter is experimental, so this is DukUI's own
//! small formatter over what CLDR's name order says: a name is written
//! family name first when the language of the name and the language of the
//! reader both put it first, as Japanese, Chinese, Korean, Vietnamese and
//! Hungarian do, and given name first otherwise. A Japanese name in a
//! Japanese interface reads "田中花子", and in an English one "Hanako
//! Tanaka".

use icu_properties::CodePointMapData;
use icu_properties::props::Script;
use unic_langid::LanguageIdentifier;

use crate::Text;
use crate::collate::is_mark;
use crate::i18n;

/// The languages that write a family name before the given one.
const FAMILY_FIRST: [&str; 6] = ["ja", "zh", "ko", "vi", "hu", "km"];

/// Holds a person's name in the parts a culture arranges differently.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PersonName {
    given: String,
    family: String,
    middle: String,
    prefix: String,
    suffix: String,
    nickname: String,
    /// The language the name is of, when it is known.
    language: Option<LanguageIdentifier>,
    /// The name is one string that is shown whole.
    whole: bool,
}

impl PersonName {
    /// A name of `given` and `family` names.
    #[must_use]
    pub fn new(given: impl Into<String>, family: impl Into<String>) -> PersonName {
        PersonName {
            given: given.into(),
            family: family.into(),
            middle: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            nickname: String::new(),
            language: None,
            whole: false,
        }
    }

    /// The given name, as the app gave it: what an avatar's color is drawn
    /// from, with the family name.
    pub(crate) fn given(&self) -> &str {
        &self.given
    }

    /// The family name, as the app gave it.
    pub(crate) fn family(&self) -> &str {
        &self.family
    }

    /// A name an app holds as one string, which is shown as it is: the
    /// string is kept whole and no order is guessed from it.
    #[must_use]
    pub fn from_one(name: impl Into<String>) -> PersonName {
        PersonName { whole: true, ..PersonName::new(name, "") }
    }

    /// The middle names, as one string with the spaces between them.
    #[must_use]
    pub fn middle(mut self, middle: impl Into<String>) -> PersonName {
        self.middle = middle.into();
        self
    }

    /// The title before the name: "Dr.".
    #[must_use]
    pub fn prefix(mut self, prefix: impl Into<String>) -> PersonName {
        self.prefix = prefix.into();
        self
    }

    /// What follows the name: "Jr.".
    #[must_use]
    pub fn suffix(mut self, suffix: impl Into<String>) -> PersonName {
        self.suffix = suffix.into();
        self
    }

    /// The name a person is known by in place of their given name.
    #[must_use]
    pub fn nickname(mut self, nickname: impl Into<String>) -> PersonName {
        self.nickname = nickname.into();
        self
    }

    /// The language the name is of, as a BCP 47 tag, which decides its
    /// order. A tag that is none leaves the language unknown, and the
    /// name follows the reader's order.
    #[must_use]
    pub fn language(mut self, tag: &str) -> PersonName {
        self.language = tag.parse().ok();
        self
    }

    /// Whether this name is written family name first for a reader of
    /// `reader`.
    fn family_first(&self, reader: &LanguageIdentifier) -> bool {
        let first =
            |language: &LanguageIdentifier| FAMILY_FIRST.contains(&language.language.as_str());
        match &self.language {
            Some(language) => first(language) && first(reader),
            None => first(reader),
        }
    }
}

/// Says how much of a name [`person_name`] writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NameStyle {
    /// The name a culture uses alone: the given name in English, and the
    /// family name where the family name comes first.
    Short,
    /// The given and family names, in the culture's order.
    Medium,
    /// All of the name: its prefix, given, middle and family names, and
    /// suffix, as a letter's address has it.
    Long,
    /// The first letter of each of the given and family names, for an
    /// avatar.
    Initials,
}

/// Writes `name` in the order and form of its language and the person's.
#[must_use]
pub fn person_name(name: &PersonName, style: NameStyle) -> Text {
    let reader = i18n::locale();
    let written = if name.whole { whole(name, style) } else { parts(name, style, &reader) };
    Text::from(written)
}

/// A name held as one string: shown as it is, or as the letters of its
/// first and last words.
fn whole(name: &PersonName, style: NameStyle) -> String {
    if style != NameStyle::Initials {
        return name.given.clone();
    }
    let mut words = name.given.split_whitespace();
    let (first, last) = (words.next(), words.next_back());
    [first, last].into_iter().flatten().map(initial).collect()
}

fn parts(name: &PersonName, style: NameStyle, reader: &LanguageIdentifier) -> String {
    let family_first = name.family_first(reader);
    let (given, family) = (name.given.as_str(), name.family.as_str());
    let (first, second) = if family_first { (family, given) } else { (given, family) };
    match style {
        NameStyle::Short => short(name, family_first),
        NameStyle::Medium => joined(&[first, second]),
        NameStyle::Long => {
            let middle = name.middle.as_str();
            let body = if family_first { [family, given, middle] } else { [given, middle, family] };
            let named = joined(&body);
            joined(&[&name.prefix, &named, &name.suffix])
        }
        NameStyle::Initials => {
            [first, second].into_iter().filter(|part| !part.is_empty()).map(initial).collect()
        }
    }
}

/// The part of the name a culture uses alone, or the other part where it
/// has only that.
fn short(name: &PersonName, family_first: bool) -> String {
    let known_as = if name.nickname.is_empty() { &name.given } else { &name.nickname };
    let (own, other) =
        if family_first { (&name.family, known_as) } else { (known_as, &name.family) };
    if own.is_empty() { other.clone() } else { own.clone() }
}

/// The parts that are not empty, apart by a space, or by nothing where
/// they are all written in a script that puts no space between words.
fn joined(parts: &[&str]) -> String {
    let parts: Vec<&str> = parts.iter().copied().filter(|part| !part.is_empty()).collect();
    let gap = if parts.iter().all(|part| part.chars().all(has_no_spaces)) { "" } else { " " };
    parts.join(gap)
}

/// Whether `letter` is of a script whose words are written with no space
/// between them: Han, Hiragana, Katakana and Hangul.
fn has_no_spaces(letter: char) -> bool {
    matches!(
        CodePointMapData::<Script>::new().get(letter),
        Script::Han | Script::Hiragana | Script::Katakana | Script::Hangul
    )
}

/// The first letter of `word`, in capitals, with the marks that follow it.
fn initial(word: &str) -> String {
    let mut letters = word.chars();
    let Some(first) = letters.next() else { return String::new() };
    let marks = letters.take_while(|&letter| is_mark(letter));
    first.to_uppercase().chain(marks).collect()
}
