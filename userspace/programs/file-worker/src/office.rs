// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Office documents and books: Office Open XML (ECMA-376), OpenDocument,
//! EPUB, which are XML files in a ZIP file, and RTF.
//!
//! Each format's text is written into a [`Page`], which holds as much as
//! was asked for and says when to stop.

use file_inside::check;
use file_inside::{Look, Pixels, Text};
use file_work::inside::{Colored, Fact, LINES_MAX, Nothing, Part, Preview, TEXT_MAX, What};

use crate::archives::zip::Zip;
use crate::given::Given;
use crate::pictures;

mod epub;
mod numbers;
mod open_document;
mod open_xml;
mod rtf;
#[cfg(test)]
mod tests;
mod xml;

/// The largest part of a document that is unpacked, in bytes.
const PART_MOST: u64 = 64 << 20;

/// The largest RTF file that is read: its pictures stand in it as text.
const RTF_MOST: u64 = 16 << 20;

/// A document's format.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Format {
    /// Word, Excel and PowerPoint, with the name of the main part.
    Word(String),
    Sheet(String),
    Slides(String),
    OpenDocument,
    Epub,
}

/// What a document says about itself.
#[derive(Debug, Default)]
struct Meta {
    title: Option<String>,
    author: Option<String>,
    pages: Option<u32>,
}

/// A word of a document's, if it can be shown.
fn shown(word: &str) -> Option<String> {
    let word = word.trim();
    (!word.is_empty() && check::word(word)).then(|| word.to_owned())
}

/// The text of a document as it is gathered, line after line.
#[derive(Debug)]
pub(crate) struct Page {
    text: String,
    parts: Vec<Part>,
    lines: usize,
    lines_most: usize,
    bytes_most: usize,
    /// Whether something did not fit.
    full: bool,
}

impl Page {
    fn new(lines_most: usize, bytes_most: usize) -> Page {
        Page {
            text: String::new(),
            parts: Vec::new(),
            lines: 0,
            lines_most,
            bytes_most,
            full: false,
        }
    }

    /// Whether nothing more fits, so that reading can stop.
    fn is_full(&self) -> bool {
        self.full
    }

    /// Adds `words`, which are `what`, without what is no letter.
    fn push(&mut self, words: &str, what: Option<What>) {
        let start = self.text.len();
        for letter in words.chars() {
            let letter = if letter == '\n' { ' ' } else { letter };
            if letter.is_control() && letter != '\t' {
                continue;
            }
            if self.lines >= self.lines_most
                || self.text.len() + letter.len_utf8() > self.bytes_most
            {
                self.full = true;
                break;
            }
            self.text.push(letter);
        }
        // The text is no longer than `u32` counts.
        let (Some(what), Ok(start), Ok(end)) =
            (what, u32::try_from(start), u32::try_from(self.text.len()))
        else {
            return;
        };
        match self.parts.last_mut() {
            Some(last) if last.end == start && last.what == what => last.end = end,
            _ if start < end => self.parts.push(Part { start, end, what }),
            _ => {}
        }
    }

    /// Adds a tab, between the cells of a row.
    fn tab(&mut self) {
        self.push("\t", None);
    }

    /// Ends the line, if it has anything.
    fn end_line(&mut self) {
        if self.text.is_empty() || self.text.ends_with('\n') {
            return;
        }
        if self.lines + 1 < self.lines_most && self.text.len() < self.bytes_most {
            self.text.push('\n');
            self.lines += 1;
        } else {
            // Whatever follows has no line.
            self.lines = self.lines_most;
        }
    }
}

/// The ZIP file in `given`.
fn zip(given: &mut Given) -> Result<Zip, Nothing> {
    let length = given.length;
    let file = given.from_the_start()?.try_clone().map_err(|_| Nothing::Unread)?;
    Ok(Zip::of(file, length)?)
}

/// A part of the file, if it has it.
fn part(zip: &Zip, name: &str) -> Result<Option<Vec<u8>>, Nothing> {
    let Some(index) = zip.find(name) else { return Ok(None) };
    Ok(Some(zip.read_whole(index, PART_MOST)?))
}

/// The format of the document in `zip`; none for any other ZIP file.
fn format(zip: &Zip) -> Option<Format> {
    let first = zip.entries().first()?;
    if first.path == b"mimetype" {
        let kind = zip.read_whole(0, 256).ok()?;
        return if kind.starts_with(b"application/epub+zip") {
            Some(Format::Epub)
        } else {
            let is_open = kind.starts_with(b"application/vnd.oasis.opendocument.");
            is_open.then_some(Format::OpenDocument)
        };
    }
    open_xml::format(&part(zip, open_xml::TYPES).ok()??)
}

/// Whether the file is a document, though maybe a broken one.
#[must_use]
pub fn is_one(given: &mut Given) -> bool {
    if given.start.starts_with(b"{\\rtf") {
        return true;
    }
    given.start.starts_with(b"PK\x03\x04") && zip(given).is_ok_and(|zip| format(&zip).is_some())
}

/// A document that was opened.
enum Document {
    Packed(Zip, Format),
    Rtf(Vec<u8>),
}

fn open(given: &mut Given) -> Result<Document, Nothing> {
    if given.start.starts_with(b"{\\rtf") {
        return Ok(Document::Rtf(given.whole(RTF_MOST)?));
    }
    let zip = zip(given)?;
    let format = format(&zip).ok_or(Nothing::Unknown)?;
    Ok(Document::Packed(zip, format))
}

impl Document {
    /// Writes the text into `page` and says what the document says of
    /// itself. A part that is broken is a fact or some text less.
    fn read(&self, page: &mut Page) -> Result<Meta, Nothing> {
        match self {
            Document::Rtf(bytes) => rtf::read(bytes, page),
            Document::Packed(zip, Format::Epub) => epub::read(zip, page),
            Document::Packed(zip, Format::OpenDocument) => open_document::read(zip, page),
            Document::Packed(zip, format) => open_xml::read(zip, format, page),
        }
    }

    /// The picture that the document carries of itself.
    fn picture(&self, side: u32) -> Result<Pixels, Nothing> {
        let Document::Packed(zip, format) = self else { return Err(Nothing::Unknown) };
        let name = match format {
            Format::Epub => epub::cover(zip),
            Format::OpenDocument => Some("Thumbnails/thumbnail.png".to_owned()),
            _ => ["jpeg", "jpg", "png"]
                .map(|ending| format!("docProps/thumbnail.{ending}"))
                .into_iter()
                .find(|name| zip.find(name).is_some()),
        };
        let bytes = name.and_then(|name| part(zip, &name).transpose());
        pictures::of(&bytes.ok_or(Nothing::Unknown)??, side)
    }
}

/// The picture the document carries.
///
/// # Errors
///
/// Why there is none.
pub fn picture(mut given: Given, side: u32) -> Result<Pixels, Nothing> {
    open(&mut given)?.picture(side)
}

/// The document's facts, picture and first lines.
///
/// # Errors
///
/// Why there is nothing.
pub fn preview(mut given: Given, side: u32) -> Result<Look, Nothing> {
    let document = open(&mut given)?;
    let mut page = Page::new(LINES_MAX, TEXT_MAX);
    let meta = document.read(&mut page)?;
    let facts =
        [meta.title.map(Fact::Title), meta.author.map(Fact::Author), meta.pages.map(Fact::Pages)];
    let pixels = document.picture(side).ok();
    let (picture, pixels) = pixels.map_or((None, Vec::new()), |it| (Some(it.picture), it.bytes));
    let Page { mut text, mut parts, full, .. } = page;
    text.truncate(text.trim_end_matches('\n').len());
    parts.retain(|part| part.end as usize <= text.len());
    let text = (!text.is_empty()).then_some(Colored { text, parts, code: false, more: full });
    let preview =
        Preview { facts: facts.into_iter().flatten().collect(), picture, text, holds: None };
    Ok(Look { preview, pixels, names: Vec::new() })
}

/// The document's words, `most` bytes at the most.
///
/// # Errors
///
/// Why there are none.
pub fn words(mut given: Given, most: usize) -> Result<Text, Nothing> {
    let document = open(&mut given)?;
    let mut page = Page::new(usize::MAX, most);
    let meta = document.read(&mut page)?;
    Ok(Text { more: page.full, text: page.text, title: meta.title })
}
