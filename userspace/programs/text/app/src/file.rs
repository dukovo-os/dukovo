// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A file as text: read from the disk and written back (design section 6).
//!
//! DukUI reads a file as it opens ([`Content`]). [`read`] is for when the
//! person says how: in which encoding, which part, or though it is no text.
//! It waits for the disk, so it runs on the blocking pool.
//!
//! A file that shows as nonsense was read in a wrong encoding: `decoded` is
//! where that is guessed.

use dukui::TextDocument;
use dukui::document::{Decoded, Encoding, LegacyEncoding, LineEnding};
use dukui::prelude::*;

use crate::content::Content;
use crate::sizes::{PART, Part};

/// How a file spells its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Form {
    /// Its letters.
    pub encoding: Encoding,
    /// The ends of its lines.
    pub ending: LineEnding,
}

/// How a file is to be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct How {
    /// The encoding the person says it has.
    pub encoding: Option<Encoding>,
    /// Whether it is shown though it is no text.
    pub anyway: bool,
    /// How much of it is read.
    pub part: Part,
}

/// How much of a file is looked at to tell whether it is text.
const LOOKED_AT: usize = 64 * 1024;

/// Reads `file` in the way that the person said.
///
/// # Errors
///
/// When it cannot be read.
pub fn read(file: &FileRef, how: How) -> Result<Content, FileError> {
    let size = file.metadata_blocking()?.size();
    let range = match how.part {
        Part::End => from_a_line(file, size.saturating_sub(PART))?..size,
        Part::Beginning => 0..PART.min(size),
        Part::Whole | Part::All => 0..size,
    };
    let end = range.end;
    let bytes =
        if range == (0..size) { file.read_blocking() } else { file.read_part_blocking(range) }?;
    Ok(Content::of(&bytes, how, end))
}

/// Where the first line at or after `at` begins, so that a part of a file
/// does not begin within a letter.
fn from_a_line(file: &FileRef, at: u64) -> Result<u64, FileError> {
    if at == 0 {
        return Ok(0);
    }
    let near = file.read_part_blocking(at..at + LOOKED_AT as u64)?;
    let line = near.iter().position(|byte| *byte == b'\n').map_or(0, |found| found + 1);
    Ok(at + line as u64)
}

/// Whether `bytes` are text: they hold no zero byte, unless a mark at their
/// start says that they are UTF-16, and few of them are control characters.
pub fn is_text(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        return true;
    }
    let start = &bytes[..bytes.len().min(LOOKED_AT)];
    let control = |byte: &&u8| matches!(byte, 1..=8 | 11 | 14..=26 | 28..=31 | 127);
    !start.contains(&0) && start.iter().filter(control).count() * 20 <= start.len()
}

/// The text of `bytes`, read as `encoding` when the person says so, with
/// whether some of it could not be read. Lines that all end alike end with a
/// line feed in the text, as what the person types does.
pub fn decoded(bytes: &[u8], encoding: Option<Encoding>) -> (TextDocument, Form, bool) {
    let decoded: Decoded = match encoding {
        Some(Encoding::Legacy(legacy)) => TextDocument::decode_with_fallback(bytes, legacy),
        _ => TextDocument::decode(bytes),
    };
    let form = Form { encoding: decoded.encoding(), ending: decoded.line_ending() };
    let lossy = decoded.lossy();
    let text = decoded.into_document();
    let text = match form.ending {
        LineEnding::CrLf => TextDocument::from(&*text.to_string().replace("\r\n", "\n")),
        LineEnding::Cr => TextDocument::from(&*text.to_string().replace('\r', "\n")),
        _ => text,
    };
    (text, form, lossy)
}

/// The encodings that stand in the menu itself, and the others by the names
/// the Encoding Standard has for them.
pub const LEGACY: [&str; 12] = [
    "windows-1252",
    "windows-1250",
    "shift_jis",
    "windows-1251",
    "koi8-r",
    "windows-1253",
    "windows-1254",
    "windows-1255",
    "windows-1256",
    "gb18030",
    "big5",
    "euc-kr",
];

/// The encodings that hold every letter, by the names [`code`] gives them.
pub const UNICODE: [&str; 4] = ["utf-8", "utf-8-mark", "utf-16le", "utf-16be"];

/// The encoding that is named so in [`UNICODE`] or [`LEGACY`].
#[must_use]
pub fn encoding(name: &str) -> Encoding {
    match name {
        "utf-8" => Encoding::Utf8,
        "utf-8-mark" => Encoding::Utf8Bom,
        "utf-16le" => Encoding::Utf16Le,
        "utf-16be" => Encoding::Utf16Be,
        name => Encoding::Legacy(LegacyEncoding::named(name).unwrap_or_default()),
    }
}

/// The name of an encoding, which [`encoding`] reads.
#[must_use]
pub fn code(encoding: Encoding) -> String {
    match encoding {
        Encoding::Utf8Bom => "utf-8-mark".to_owned(),
        Encoding::Utf16Le => "utf-16le".to_owned(),
        Encoding::Utf16Be => "utf-16be".to_owned(),
        Encoding::Legacy(legacy) => legacy.name().to_ascii_lowercase(),
        _ => "utf-8".to_owned(),
    }
}

/// What an encoding is called, by its [`LEGACY`] name or as Unicode's.
#[must_use]
pub fn encoding_name(encoding: Encoding) -> Text {
    let Encoding::Legacy(legacy) = encoding else {
        return match encoding {
            Encoding::Utf8Bom => t!("text-encoding-utf-8-mark"),
            Encoding::Utf16Le => t!("text-encoding-utf-16"),
            Encoding::Utf16Be => t!("text-encoding-utf-16-big"),
            _ => t!("text-encoding-utf-8"),
        };
    };
    match legacy.name().to_ascii_lowercase().as_str() {
        "windows-1252" => t!("text-encoding-western"),
        "windows-1250" => t!("text-encoding-central-european"),
        "shift_jis" => t!("text-encoding-japanese"),
        "windows-1251" => t!("text-encoding-cyrillic"),
        "koi8-r" => t!("text-encoding-cyrillic-koi"),
        "windows-1253" => t!("text-encoding-greek"),
        "windows-1254" => t!("text-encoding-turkish"),
        "windows-1255" => t!("text-encoding-hebrew"),
        "windows-1256" => t!("text-encoding-arabic"),
        "gb18030" => t!("text-encoding-chinese"),
        "big5" => t!("text-encoding-chinese-traditional"),
        "euc-kr" => t!("text-encoding-korean"),
        _ => Text::data(legacy.name()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::FileExt;

    use dukui::testing::file_ref;

    use super::{How, read};
    use crate::sizes::{HUGE, PART, Part};

    #[test]
    fn the_end_of_a_huge_file_begins_with_a_whole_line() {
        let folder = std::env::temp_dir().join(format!("text-end-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("access.log");
        // The disk holds nothing of what lies before.
        let file = fs::File::create(&path).unwrap();
        file.write_all_at(b"Gr\xc3\xb6\xc3\x9fe\nlast\n", HUGE + PART).unwrap();
        file.write_all_at(b"cut\nfirst\n", HUGE + 14).unwrap();
        // The zeros between are no text.
        let how = How { part: Part::End, anyway: true, ..How::default() };
        let end = read(&file_ref(&path), how).unwrap();
        assert!(end.text.slice(0..6).starts_with("first\n"));
        assert!(end.text.slice(end.text.len() - 5..end.text.len()).ends_with("last\n"));
        assert_eq!(end.bytes_read(), HUGE + PART + 13);
        fs::remove_dir_all(folder).unwrap();
    }
}
