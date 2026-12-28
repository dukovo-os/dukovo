// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one file that Help reads: every page's Markdown, what each page is
//! and an index of their words, made when the system is built.
//!
//! [`make`] writes it from the handbook, the man pages and the answers,
//! and [`Pack`] reads it. When a page reads wrong, look at [`scd`] for a
//! man page and at `make` for a chapter; when search finds the wrong page
//! first, at [`Pack::search`].

pub mod make;
pub mod scd;

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

/// What a pack begins with: its form and the form's number.
const MAGIC: &[u8; 8] = b"DKHELP1\n";

/// The most bytes of a pack that is read, several times what the system's
/// own has.
pub const MOST: usize = 64 << 20;

/// The most words of a search that count.
const MOST_WORDS: usize = 16;

/// Words that a question has and a page's subject has not.
const EVERYDAY: &[&str] = &[
    "a", "an", "and", "can", "do", "does", "for", "how", "i", "in", "is", "it", "my", "of", "on",
    "the", "to", "what", "why", "with",
];

/// Where a page is listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Topic {
    /// The first page.
    Start,
    /// Windows, the screen, keys, sound.
    Desktop,
    /// Files, Atlas and what opens them.
    Files,
    /// Programs and where they come from.
    Apps,
    /// The network and other computers.
    Network,
    /// Updates, snapshots and backups.
    Backups,
    /// Accounts, keys and permissions.
    Privacy,
    /// The screen reader, text size, braille.
    Accessibility,
    /// The man pages.
    Commands,
    /// Everything else.
    Reference,
}

impl Topic {
    /// Every topic, in the order the list has them.
    pub const ALL: [Topic; 10] = [
        Topic::Start,
        Topic::Desktop,
        Topic::Files,
        Topic::Apps,
        Topic::Network,
        Topic::Backups,
        Topic::Privacy,
        Topic::Accessibility,
        Topic::Commands,
        Topic::Reference,
    ];
}

/// What a page is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    /// One thing the person wants to do.
    Answer,
    /// A chapter of the handbook.
    Chapter,
    /// A man page.
    Manual,
}

/// The "Do it" button of an answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoIt {
    /// What it opens: a `settings://` address or `page:ID`.
    pub link: String,
    /// What the line beside the button says.
    pub says: String,
}

/// A page, without its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// Its name: `backup(8)` for a man page, `desktop` for a chapter,
    /// `get-a-deleted-file-back` for an answer.
    pub id: String,
    /// What it is called.
    pub title: String,
    /// What it is about, in one line; may be empty.
    pub summary: String,
    /// What it is.
    pub kind: Kind,
    /// Where it is listed.
    pub topic: Topic,
    /// The button of an answer that has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub do_it: Option<DoIt>,
    /// Where its Markdown begins behind the header.
    at: usize,
    /// How many bytes it has.
    len: usize,
}

/// The header: the pages and, for each word, the pages that have it and how
/// much it says about them.
#[derive(Default, Serialize, Deserialize)]
struct Index {
    pages: Vec<Page>,
    words: BTreeMap<String, Vec<(u32, u16)>>,
}

/// Why a file is no pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Broken {
    /// It does not begin as one does, or is of another form.
    Form,
    /// It is cut short, too large, or its parts do not fit.
    Size,
    /// Its header does not read.
    Header,
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Broken::Form => "not a file of Help's pages",
            Broken::Size => "a file of Help's pages of the wrong size",
            Broken::Header => "a file of Help's pages whose list does not read",
        })
    }
}

impl std::error::Error for Broken {}

/// A pack that is read.
pub struct Pack {
    index: Index,
    text: String,
}

impl Pack {
    /// Reads a pack.
    ///
    /// # Errors
    ///
    /// If `bytes` are no whole pack.
    pub fn read(mut bytes: Vec<u8>) -> Result<Pack, Broken> {
        if bytes.len() > MOST {
            return Err(Broken::Size);
        }
        if !bytes.starts_with(MAGIC) {
            return Err(Broken::Form);
        }
        let header = bytes.get(8..12).and_then(|b| b.try_into().ok()).ok_or(Broken::Size)?;
        let end = 12_usize.saturating_add(u32::from_le_bytes(header) as usize);
        let index = bytes.get(12..end).ok_or(Broken::Size)?;
        let index: Index = serde_json::from_slice(index).map_err(|_| Broken::Header)?;
        let text = String::from_utf8(bytes.split_off(end)).map_err(|_| Broken::Header)?;
        let fits = |page: &Page| text.get(page.at..page.at.saturating_add(page.len)).is_some();
        if !index.pages.iter().all(fits) {
            return Err(Broken::Size);
        }
        Ok(Pack { index, text })
    }

    /// Its pages: the answers first, then chapters in the handbook's order,
    /// then man pages by name.
    #[must_use]
    pub fn pages(&self) -> &[Page] {
        &self.index.pages
    }

    /// The page `id` names: its own name, or a chapter's file name with
    /// `.md`, as chapters link to one another.
    #[must_use]
    pub fn page(&self, id: &str) -> Option<&Page> {
        let id = id.strip_suffix(".md").unwrap_or(id);
        self.index.pages.iter().find(|page| page.id == id)
    }

    /// The Markdown of a page of this pack.
    #[must_use]
    pub fn markdown(&self, page: &Page) -> &str {
        self.text.get(page.at..page.at.saturating_add(page.len)).unwrap_or_default()
    }

    /// The pages that have every word of `asked`, or a word that begins with
    /// it, the best first. Words such as "how" and "the" count only where
    /// there are no others.
    #[must_use]
    pub fn search(&self, asked: &str, most: usize) -> Vec<&Page> {
        let mut wanted: Vec<String> = words(asked).take(MOST_WORDS).collect();
        if wanted.iter().any(|word| !EVERYDAY.contains(&word.as_str())) {
            wanted.retain(|word| !EVERYDAY.contains(&word.as_str()));
        }
        let mut found: Option<BTreeMap<u32, u32>> = None;
        for word in &wanted {
            let mut here: BTreeMap<u32, u32> = BTreeMap::new();
            let begins = self.index.words.range(word.clone()..);
            for (known, pages) in begins.take_while(|(known, _)| known.starts_with(word)) {
                // The word itself says more than one that only begins so.
                let times = if known == word { 4 } else { 1 };
                for &(page, weight) in pages {
                    let score = here.entry(page).or_default();
                    *score = (*score).max(u32::from(weight) * times);
                }
            }
            found = Some(match found {
                None => here,
                Some(before) => before
                    .into_iter()
                    .filter_map(|(page, score)| Some((page, score + here.get(&page)?)))
                    .collect(),
            });
        }
        let mut found: Vec<(u32, u32)> = found.unwrap_or_default().into_iter().collect();
        found.sort_by_key(|&(page, score)| (std::cmp::Reverse(score), page));
        let page = |(at, _): (u32, u32)| self.index.pages.get(at as usize);
        found.into_iter().filter_map(page).take(most).collect()
    }
}

/// The words of `text`, in small letters.
fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}
