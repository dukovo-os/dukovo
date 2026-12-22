// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The emoji and symbols the picker holds, read from `data/emoji/en.txt`,
//! which `tools/dukui/emoji.py` writes from Unicode's and CLDR's files.
//!
//! The file is compiled in and parsed once, on first use. A line with no
//! tab is a comment (it starts with `#`) or the start of a group (`@` and
//! the group's key); every other line is one entry, its fields separated
//! by tabs: the text, its name, its keywords separated by semicolons, and,
//! for an emoji that has skin tones, its five variants of the same tone
//! throughout, light to dark, separated by spaces. A mixed-tone variant
//! (two people of different tones) is not in the file.
//!
//! When an emoji is missing from the picker, look for its line in the file
//! first, then for the group it is under.

use serde::{Deserialize, Serialize};

use std::collections::HashMap;
use std::sync::OnceLock;

/// The file, as `tools/dukui/emoji.py` writes it.
const FILE: &str = include_str!("../../data/emoji/en.txt");

/// A part of the picker: the groups of emoji, then the groups of symbols.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Group {
    Smileys,
    People,
    Animals,
    Food,
    Travel,
    Activities,
    Objects,
    Symbols,
    Flags,
    Arrows,
    Math,
    Currency,
    Punctuation,
    Letters,
}

impl Group {
    /// Every group, in the order the picker lists them.
    pub(crate) const ALL: [Group; 14] = [
        Group::Smileys,
        Group::People,
        Group::Animals,
        Group::Food,
        Group::Travel,
        Group::Activities,
        Group::Objects,
        Group::Symbols,
        Group::Flags,
        Group::Arrows,
        Group::Math,
        Group::Currency,
        Group::Punctuation,
        Group::Letters,
    ];

    /// The name the data file and the picker's messages
    /// (`dukui-emoji-group-KEY`) know the group by.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Group::Smileys => "smileys",
            Group::People => "people",
            Group::Animals => "animals",
            Group::Food => "food",
            Group::Travel => "travel",
            Group::Activities => "activities",
            Group::Objects => "objects",
            Group::Symbols => "symbols",
            Group::Flags => "flags",
            Group::Arrows => "arrows",
            Group::Math => "math",
            Group::Currency => "currency",
            Group::Punctuation => "punctuation",
            Group::Letters => "letters",
        }
    }

    fn from_key(key: &str) -> Option<Group> {
        Group::ALL.into_iter().find(|group| group.key() == key)
    }
}

/// A skin tone, which the picker applies to the emoji that have one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Tone {
    /// The yellow of the plain emoji.
    #[default]
    Plain,
    Light,
    MediumLight,
    Medium,
    MediumDark,
    Dark,
}

impl Tone {
    /// Every tone, the plain one first and then light to dark.
    pub(crate) const ALL: [Tone; 6] =
        [Tone::Plain, Tone::Light, Tone::MediumLight, Tone::Medium, Tone::MediumDark, Tone::Dark];

    /// The name the picker's messages (`dukui-emoji-tone-KEY`) know the
    /// tone by.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Tone::Plain => "plain",
            Tone::Light => "light",
            Tone::MediumLight => "medium-light",
            Tone::Medium => "medium",
            Tone::MediumDark => "medium-dark",
            Tone::Dark => "dark",
        }
    }

    /// Where the tone's variant stands in an entry's list, or none for the
    /// plain tone.
    fn slot(self) -> Option<usize> {
        Tone::ALL.iter().position(|tone| *tone == self)?.checked_sub(1)
    }
}

/// One emoji or symbol.
#[derive(Debug)]
pub(crate) struct Entry {
    pub(crate) group: Group,
    /// The plain form.
    text: &'static str,
    /// What it is called, in English.
    pub(crate) name: &'static str,
    /// Words that find it besides its name, separated by semicolons.
    keywords: &'static str,
    /// The variants of one tone throughout, light to dark.
    tones: Option<[&'static str; 5]>,
}

impl Entry {
    /// The text to commit for `tone`: the variant of that tone when the
    /// entry has one, else the plain form.
    pub(crate) fn text(&self, tone: Tone) -> &'static str {
        match (self.tones, tone.slot()) {
            (Some(variants), Some(slot)) => variants[slot],
            _ => self.text,
        }
    }

    /// Whether it comes in skin tones.
    pub(crate) fn has_tones(&self) -> bool {
        self.tones.is_some()
    }

    /// Whether every word of `words` begins a word of its name or, when
    /// `keywords` is set, of its keywords.
    fn begun_by(&self, words: &[String], keywords: bool) -> bool {
        let named = |word: &str| self.name.split(not_a_letter).any(|have| starts_with(have, word));
        let keyed = |word: &str| {
            keywords && self.keywords.split([';', ' ', '-']).any(|have| starts_with(have, word))
        };
        words.iter().all(|word| named(word) || keyed(word))
    }
}

/// Whether `word` is not part of a word of a name.
fn not_a_letter(letter: char) -> bool {
    !letter.is_alphanumeric()
}

/// Whether `word` begins with the lowercase `prefix`, whatever the case of
/// its ASCII letters.
fn starts_with(word: &str, prefix: &str) -> bool {
    word.as_bytes()
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix.as_bytes()))
}

/// Every entry, in the file's order, and how to find one by its text.
pub(crate) struct Data {
    entries: Vec<Entry>,
    /// The entry of each text it can be committed as, and the tone that
    /// text is of.
    by_text: HashMap<&'static str, (usize, Tone)>,
}

impl Data {
    /// Reads `file`, which is the whole data file.
    ///
    /// # Panics
    ///
    /// When `file` is not in the format above; the compiled-in file is
    /// read by a unit test.
    fn read(file: &'static str) -> Data {
        let mut entries = Vec::new();
        let mut group = None;
        for line in file.lines() {
            let mut fields = line.split('\t');
            let (Some(text), Some(name)) = (fields.next(), fields.next()) else {
                if let Some(key) = line.strip_prefix('@') {
                    group = Some(Group::from_key(key).unwrap_or_else(|| {
                        panic!("the emoji data names the group {key:?}, which the picker lacks")
                    }));
                }
                continue;
            };
            let group = group.expect("the emoji data starts a group before its first entry");
            let keywords = fields.next().unwrap_or_default();
            let tones = fields.next().map(|list| {
                let variants: Vec<&'static str> = list.split(' ').collect();
                <[&'static str; 5]>::try_from(variants)
                    .unwrap_or_else(|_| panic!("the emoji data gives {text} other than 5 tones"))
            });
            entries.push(Entry { group, text, name, keywords, tones });
        }
        let mut by_text = HashMap::new();
        for (index, entry) in entries.iter().enumerate() {
            by_text.insert(entry.text, (index, Tone::Plain));
            if entry.has_tones() {
                for tone in &Tone::ALL[1..] {
                    by_text.insert(entry.text(*tone), (index, *tone));
                }
            }
        }
        Data { entries, by_text }
    }

    /// Every entry, in the picker's order.
    pub(crate) fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The text of a waving hand in `tone`, which the picker draws the
    /// skin tones' swatches with.
    pub(crate) fn waving_hand(&self, tone: Tone) -> &'static str {
        const HAND: &str = "\u{1F44B}";
        self.find(HAND).map_or(HAND, |(index, _)| self.entries[index].text(tone))
    }

    /// The place in `entries()` of the entry that `text` is a form of, and
    /// the tone that form has.
    pub(crate) fn find(&self, text: &str) -> Option<(usize, Tone)> {
        self.by_text.get(text).copied()
    }

    /// The entries `query` finds, as places in `entries()`: the one whose
    /// text it is, then those whose names have a word that each of the
    /// query's words begins, then those with the words among their
    /// keywords too. None for a query of no words.
    pub(crate) fn search(&self, query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        let words: Vec<String> =
            query.split(not_a_letter).filter(|word| !word.is_empty()).map(str::to_owned).collect();
        let exact = self.by_text.get(query.as_str()).map(|(index, _)| *index);
        if words.is_empty() && exact.is_none() {
            return Vec::new();
        }
        let named = |index: &usize| self.entries[*index].begun_by(&words, false);
        let keyed = |index: &usize| self.entries[*index].begun_by(&words, true);
        let all = 0..self.entries.len();
        let mut found: Vec<usize> = exact.into_iter().collect();
        if !words.is_empty() {
            found.extend(all.clone().filter(|index| Some(*index) != exact).filter(named));
            found.extend(all.filter(|index| Some(*index) != exact && !named(index)).filter(keyed));
        }
        found
    }
}

/// The picker's data, read on first use.
pub(crate) fn data() -> &'static Data {
    static DATA: OnceLock<Data> = OnceLock::new();
    DATA.get_or_init(|| Data::read(FILE))
}
