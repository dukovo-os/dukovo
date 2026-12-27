// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Office documents and books: Office Open XML (ECMA-376), OpenDocument,
//! EPUB, which are XML files in a ZIP file, and RTF.
//!
//! Each format's text is written into a [`Page`].

use file_inside::check;
use file_inside::{Look, Pixels, Text};
use file_work::inside::{Fact, LINES_MAX, Nothing, Preview, TEXT_MAX};

use crate::archives::zip::Zip;
use crate::given::Given;
use crate::page::Page;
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
    /// A text, slides or a drawing.
    OpenDocument,
    OpenSheet,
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
            let kind = kind.strip_prefix(b"application/vnd.oasis.opendocument.")?;
            let is_sheet = kind.starts_with(b"spreadsheet");
            Some(if is_sheet { Format::OpenSheet } else { Format::OpenDocument })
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
            Document::Packed(zip, Format::OpenDocument | Format::OpenSheet) => {
                open_document::read(zip, page)
            }
            Document::Packed(zip, format) => open_xml::read(zip, format, page),
        }
    }

    /// The picture that the document carries of itself.
    fn picture(&self, side: u32) -> Result<Pixels, Nothing> {
        let Document::Packed(zip, format) = self else { return Err(Nothing::Unknown) };
        let name = match format {
            Format::Epub => epub::cover(zip),
            Format::OpenDocument | Format::OpenSheet => Some("Thumbnails/thumbnail.png".to_owned()),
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
    let facts = facts.into_iter().flatten().collect();
    let is_sheet = matches!(document, Document::Packed(_, Format::Sheet(_) | Format::OpenSheet));
    let text = if is_sheet { page.in_columns() } else { page.colored() };
    let preview = Preview { facts, picture, text, holds: None };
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
    let (text, more) = page.words();
    Ok(Text { text, title: meta.title, more })
}
