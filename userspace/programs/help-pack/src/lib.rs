// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The one file that Help reads: every page's Markdown, what each page is
//! and an index of their words, made when the system is built.
//!
//! [`make`] writes it from the handbook, the man pages and the answers,
//! and [`Pack`] reads it. When a page reads wrong, look at [`scd`] for a
//! man page and at `make` for a chapter; when search finds the wrong page
//! first, at `search`. A program's own page, which is not in the tree, is
//! read by `html`.

#![forbid(unsafe_code)]

mod html;
pub mod make;
pub mod scd;
mod search;

use std::collections::BTreeMap;
use std::fmt;

use miniz_oxide::inflate::decompress_to_vec_with_limit;
use serde::{Deserialize, Serialize};

/// What a pack begins with: its form and the form's number.
const MAGIC: &[u8; 8] = b"DKHELP2\n";

/// The most bytes of a pack that is read, several times what the system's
/// own has.
pub const MOST: usize = 32 << 20;

/// The most bytes that its header, or one page, has when it is unpacked: the
/// longest page is that of a shell, with half of one MiB.
const MOST_UNPACKED: usize = 32 << 20;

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
    /// The name of the icon beside it.
    pub icon: String,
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
    /// It is the man page of a program that is not the system's own.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub of_another: bool,
    /// The button of an answer that has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub do_it: Option<DoIt>,
    /// Where its Markdown begins behind the header, compressed.
    at: usize,
    /// How many bytes it has so.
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
    /// The text of a page does not read.
    Page,
}

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Broken::Form => "not a file of Help's pages",
            Broken::Size => "a file of Help's pages of the wrong size",
            Broken::Header => "a file of Help's pages whose list does not read",
            Broken::Page => "a page of Help that does not read",
        })
    }
}

impl std::error::Error for Broken {}

/// A pack that is read. The texts stay compressed, each on its own: a person
/// reads a few of them.
pub struct Pack {
    index: Index,
    texts: Vec<u8>,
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
        let index = unpacked(index).ok_or(Broken::Header)?;
        let index: Index = serde_json::from_slice(&index).map_err(|_| Broken::Header)?;
        bytes.drain(..end);
        let pack = Pack { index, texts: bytes };
        if !pack.index.pages.iter().all(|page| pack.packed(page).is_some()) {
            return Err(Broken::Size);
        }
        Ok(pack)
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
    ///
    /// # Errors
    ///
    /// If the file was damaged there.
    pub fn markdown(&self, page: &Page) -> Result<String, Broken> {
        let text = self.packed(page).and_then(unpacked).ok_or(Broken::Page)?;
        String::from_utf8(text).map_err(|_| Broken::Page)
    }

    fn packed(&self, page: &Page) -> Option<&[u8]> {
        self.texts.get(page.at..page.at.checked_add(page.len)?)
    }
}

fn unpacked(bytes: &[u8]) -> Option<Vec<u8>> {
    decompress_to_vec_with_limit(bytes, MOST_UNPACKED).ok()
}

/// The words of `text`, in small letters.
fn words(text: &str) -> impl Iterator<Item = String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small() -> Vec<u8> {
        let mut made = make::Made::default();
        for name in ["one", "two"] {
            let text = format!("# {name}\n\nThe page {name} says {name}.\n");
            made.add(name, name, "", Kind::Chapter, Topic::Files, None, &text).unwrap();
        }
        made.finish().unwrap()
    }

    #[test]
    fn a_page_reads_as_it_was_written() {
        let pack = Pack::read(small()).unwrap();
        let two = pack.page("two").unwrap();
        assert_eq!(pack.markdown(two).unwrap(), "# two\n\nThe page two says two.\n");
    }

    #[test]
    fn a_pack_with_any_byte_changed_or_cut_off_reads_or_says_why_not() {
        let whole = small();
        for at in 0..whole.len() {
            assert!(Pack::read(whole[..at].to_vec()).is_err(), "cut at {at}");
            let mut other = whole.clone();
            other[at] ^= 0x55;
            if let Ok(pack) = Pack::read(other) {
                let texts = pack.pages().iter().map(|page| pack.markdown(page));
                assert!(texts.count() <= 2);
            }
        }
    }

    #[test]
    fn a_page_that_unpacks_to_more_than_any_has_does_not_read() {
        let zeros = miniz_oxide::deflate::compress_to_vec(&vec![0; MOST_UNPACKED + 1], 1);
        assert!(zeros.len() < 1 << 20);
        assert!(unpacked(&zeros).is_none());
    }
}
