// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Reading and writing a document's file (section 14.6 of the design): a
//! file opens as it is found and saves as it was.
//!
//! A decoded document keeps its text with the line breaks the file had,
//! `\r\n` and all, rather than rewriting them to `\n` and remembering which
//! lines differed. A side table of odd lines would have to follow every
//! edit, and a rope that holds the file's own text needs none. What the
//! file used is [`Decoded::line_ending`], and [`TextDocument::encode`]
//! writes every break as the ending it is given, so a line the person
//! typed takes the ending of the file. A `Mixed` file is saved with each
//! break as the text holds it, so a line typed into one keeps `\n`.

use std::cell::Cell;
use std::error::Error;
use std::fmt;

use super::{Encoding, LegacyEncoding, LineEnding, TextDocument};
use crate::{Reason, Text};

/// Holds a file's text read from its bytes, with what the bytes were.
#[derive(Clone, Debug)]
pub struct Decoded {
    document: TextDocument,
    encoding: Encoding,
    line_ending: LineEnding,
    lossy: bool,
}

impl Decoded {
    /// The text.
    #[must_use]
    pub fn document(&self) -> &TextDocument {
        &self.document
    }

    /// The text, taken.
    #[must_use]
    pub fn into_document(self) -> TextDocument {
        self.document
    }

    /// How the file spelled its characters.
    #[must_use]
    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// How the file ended its lines.
    #[must_use]
    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    /// Whether some bytes were no characters of the encoding and became
    /// replacement marks (U+FFFD): saving the document in place would lose
    /// them.
    #[must_use]
    pub fn lossy(&self) -> bool {
        self.lossy
    }
}

/// Says why a document cannot be written in a legacy encoding: the first
/// character that encoding has no spelling for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unencodable {
    character: char,
    offset: usize,
    line: usize,
    encoding: LegacyEncoding,
}

impl Unencodable {
    /// The first character that does not fit.
    #[must_use]
    pub fn character(&self) -> char {
        self.character
    }

    /// Where it starts in the document, in bytes.
    #[must_use]
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// The line it is on, counted from 1.
    #[must_use]
    pub fn line(&self) -> usize {
        self.line
    }

    /// The encoding that cannot spell it.
    #[must_use]
    pub fn encoding(&self) -> LegacyEncoding {
        self.encoding
    }
}

impl Reason for Unencodable {
    fn reason(&self) -> Text {
        Text::message("dukui-document-unencodable")
            .arg("encoding", self.encoding.name())
            .arg("character", self.character.to_string())
            .arg("line", self.line)
    }
}

impl fmt::Display for Unencodable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} has no spelling in {}, at byte {} on line {}",
            self.character.escape_unicode(),
            self.encoding,
            self.offset,
            self.line
        )
    }
}

impl Error for Unencodable {}

thread_local! {
    /// While this thread writes a draft, whether [`TextDocument::encode`]
    /// took another encoding for it than it was given.
    static FOR_DRAFT: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Calls `write`, in which [`TextDocument::encode`] never fails, and says as
/// well whether a text is in another encoding for that.
pub(super) fn for_draft<R>(write: impl FnOnce() -> R) -> (R, bool) {
    /// Ends it when `write` panics as well.
    struct Ends;
    impl Drop for Ends {
        fn drop(&mut self) {
            FOR_DRAFT.set(None);
        }
    }
    FOR_DRAFT.set(Some(false));
    let _ends = Ends;
    let written = write();
    (written, FOR_DRAFT.get().unwrap_or_default())
}

impl TextDocument {
    /// Reads a file's bytes as they are found: by their byte order mark if
    /// they have one, as UTF-8 if they are valid UTF-8, and otherwise as
    /// `windows-1252`, as a browser reads a page that names no encoding.
    #[must_use]
    pub fn decode(bytes: &[u8]) -> Decoded {
        TextDocument::decode_with_fallback(bytes, LegacyEncoding::default())
    }

    /// [`decode`](TextDocument::decode), reading bytes that are no UTF-8
    /// and have no byte order mark as `fallback`.
    #[must_use]
    pub fn decode_with_fallback(bytes: &[u8], fallback: LegacyEncoding) -> Decoded {
        let (encoding, text, lossy) =
            if let Some((marked, mark_len)) = encoding_rs::Encoding::for_bom(bytes) {
                let encoding = if marked == encoding_rs::UTF_16LE {
                    Encoding::Utf16Le
                } else if marked == encoding_rs::UTF_16BE {
                    Encoding::Utf16Be
                } else {
                    Encoding::Utf8Bom
                };
                let (text, had_errors) = marked.decode_without_bom_handling(&bytes[mark_len..]);
                (encoding, text, had_errors)
            } else if let Ok(text) = std::str::from_utf8(bytes) {
                (Encoding::Utf8, text.into(), false)
            } else {
                let (text, had_errors) = fallback.0.decode_without_bom_handling(bytes);
                (Encoding::Legacy(fallback), text, had_errors)
            };
        Decoded {
            line_ending: LineEnding::of(&text),
            document: TextDocument::from(&*text),
            encoding,
            lossy,
        }
    }

    /// The document as a file's bytes: in `encoding`, with every line break
    /// written as `line_ending`, or as the text holds it for
    /// [`LineEnding::Mixed`]. The encodings with a byte order mark write it.
    ///
    /// # Errors
    ///
    /// If `encoding` is a legacy one and a character of the document has no
    /// spelling in it, which names the first. UTF-8 and UTF-16 spell every
    /// character. A draft that DukUI keeps of the document meanwhile holds
    /// such a text in UTF-8, so nothing is lost.
    pub fn encode(
        &self,
        encoding: Encoding,
        line_ending: LineEnding,
    ) -> Result<Vec<u8>, Unencodable> {
        let mut bytes = Vec::with_capacity(self.len());
        match encoding {
            Encoding::Utf8 | Encoding::Utf8Bom => {
                if encoding == Encoding::Utf8Bom {
                    bytes.extend_from_slice(b"\xEF\xBB\xBF");
                }
                self.write_text(line_ending, |text, _| {
                    bytes.extend_from_slice(text.as_bytes());
                    Ok(())
                })?;
            }
            Encoding::Utf16Le | Encoding::Utf16Be => {
                let little = encoding == Encoding::Utf16Le;
                let unit_bytes =
                    |unit: u16| if little { unit.to_le_bytes() } else { unit.to_be_bytes() };
                bytes.extend_from_slice(&unit_bytes(0xFEFF));
                self.write_text(line_ending, |text, _| {
                    bytes.extend(text.encode_utf16().flat_map(unit_bytes));
                    Ok(())
                })?;
            }
            Encoding::Legacy(legacy) => match self.encode_legacy(legacy, line_ending, &mut bytes) {
                Err(_) if FOR_DRAFT.get().is_some() => {
                    FOR_DRAFT.set(Some(true));
                    return self.encode(Encoding::Utf8Bom, line_ending);
                }
                encoded => encoded?,
            },
        }
        Ok(bytes)
    }

    fn encode_legacy(
        &self,
        legacy: LegacyEncoding,
        line_ending: LineEnding,
        bytes: &mut Vec<u8>,
    ) -> Result<(), Unencodable> {
        let mut encoder = legacy.0.new_encoder();
        let mut write = |text: &str, offset: usize, last: bool| {
            let room = encoder
                .max_buffer_length_from_utf8_without_replacement(text.len())
                .expect("the length of a chunk of text does not overflow");
            let written = bytes.len();
            bytes.resize(written + room, 0);
            let (result, read, put) =
                encoder.encode_from_utf8_without_replacement(text, &mut bytes[written..], last);
            bytes.truncate(written + put);
            match result {
                encoding_rs::EncoderResult::InputEmpty => Ok(()),
                encoding_rs::EncoderResult::Unmappable(character) => {
                    let offset = offset + read - character.len_utf8();
                    Err(Unencodable {
                        character,
                        offset,
                        line: self.rope.byte_to_line(offset) + 1,
                        encoding: legacy,
                    })
                }
                encoding_rs::EncoderResult::OutputFull => {
                    unreachable!("the buffer holds the longest output the text can make")
                }
            }
        };
        self.write_text(line_ending, |text, offset| write(text, offset, false))?;
        // A stateful encoding, such as ISO-2022-JP, returns to ASCII here.
        write("", self.len(), true)
    }

    /// Passes the document's text to `write` in pieces, each with the
    /// offset it starts at in the document, with each line break replaced
    /// by `line_ending`'s unless that is [`LineEnding::Mixed`].
    fn write_text<E>(
        &self,
        line_ending: LineEnding,
        mut write: impl FnMut(&str, usize) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut chunk_start = 0;
        for chunk in self.rope.chunks() {
            let Some(replacement) = line_ending.text() else {
                write(chunk, chunk_start)?;
                chunk_start += chunk.len();
                continue;
            };
            // The rope never splits a `\r\n` over two chunks.
            let mut at = 0;
            while let Some(found) = chunk[at..].find(['\r', '\n']) {
                let line_break = at + found;
                write(&chunk[at..line_break], chunk_start + at)?;
                write(replacement, chunk_start + line_break)?;
                at = line_break + if chunk[line_break..].starts_with("\r\n") { 2 } else { 1 };
            }
            write(&chunk[at..], chunk_start + at)?;
            chunk_start += chunk.len();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
