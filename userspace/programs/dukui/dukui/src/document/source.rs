// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A document as the editing core reads it (`dukui_text::edit::Source`):
//! a paragraph at a time, found by the rope's own index of its lines, so a
//! key typed into a long document reads only the paragraphs it touches.

use std::borrow::Cow;
use std::ops::Range;

use dukui_text::edit::Source;

use super::{TextDocument, breaks};

impl Source for TextDocument {
    fn len(&self) -> usize {
        TextDocument::len(self)
    }

    fn paragraph(&self, offset: usize) -> Range<usize> {
        TextDocument::paragraph(self, offset.min(self.len()))
    }

    fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        TextDocument::slice(self, range)
    }

    fn floor_char(&self, offset: usize) -> usize {
        let offset = offset.min(self.len());
        let (chunk, start, ..) = self.rope.chunk_at_byte(offset);
        start + chunk.floor_char_boundary(offset - start)
    }

    fn break_at(&self, at: usize) -> usize {
        // A carriage return and its line feed are always in one piece.
        let (chunk, from, ..) = self.rope.chunk_at_byte(at.min(self.len()));
        let at = chunk.floor_char_boundary(at.min(self.len()) - from);
        let bytes = chunk.as_bytes();
        let inside = at > 0 && bytes[at - 1..].starts_with(b"\r\n");
        if inside { 0 } else { breaks::starting(&bytes[at..]) }
    }

    fn break_before(&self, at: usize) -> usize {
        let Some(last) = Source::floor_char(self, at).checked_sub(1) else { return 0 };
        let (chunk, from, ..) = self.rope.chunk_at_byte(last);
        let (bytes, last) = (chunk.as_bytes(), last - from);
        let inside = bytes[last..].starts_with(b"\r\n");
        if inside { 0 } else { breaks::ending(&bytes[..=last]) }
    }

    fn paragraph_index(&self, offset: usize) -> usize {
        self.rope.byte_to_line(offset.min(self.len()))
    }

    fn paragraph_start(&self, index: usize) -> Option<usize> {
        (index < self.rope.len_lines()).then(|| self.rope.line_to_byte(index))
    }
}

#[cfg(test)]
mod tests {
    use dukui_text::edit::Source;

    use crate::TextDocument;

    /// Texts with every kind of line break, at the ends too.
    const TEXTS: [&str; 6] = [
        "",
        "one line",
        "a\r\nb\rc\u{2028}d\u{85}e\nf\u{2029}g\u{b}h\u{c}i",
        "\n\n\r\n",
        "trailing\r\n",
        "é\u{301}\n日本\r\n",
    ];

    #[test]
    fn a_line_is_found_in_every_piece_of_a_large_document() {
        // The rope keeps some thousand bytes in a piece: lines of every
        // length lie in one, across two, and over several.
        let mut text = String::new();
        for line in 0..400 {
            text.push_str(&"ä€b".repeat(line * 7 % 50 + usize::from(line % 90 == 0) * 2000));
            text.push_str(["\n", "\r\n", "\u{85}", "\u{2028}", "\r", "\n\n"][line % 6]);
        }
        let document = TextDocument::from(text.as_str());
        let mut start = 0;
        while start < text.len() {
            let end = text.paragraph(start).end;
            let gap = text.break_at(end);
            for offset in [start, usize::midpoint(start, end), end] {
                assert_eq!(Source::paragraph(&document, offset), start..end);
            }
            assert_eq!(document.break_at(end), gap);
            assert_eq!(document.break_before(end + gap), gap);
            start = end + gap;
        }
        assert_eq!(Source::paragraph(&document, text.len()), text.len()..text.len());
    }

    #[test]
    fn a_document_reads_as_its_text_does() {
        for text in TEXTS {
            let document = TextDocument::from(text);
            assert_eq!(Source::len(&document), text.len());
            // The core never asks inside a carriage return and line feed.
            let inside = |at: usize| {
                text.as_bytes()[..at].ends_with(b"\r") && text.as_bytes()[at..].starts_with(b"\n")
            };
            for offset in (0..=text.len()).filter(|&at| !inside(at)) {
                assert_eq!(
                    Source::paragraph(&document, offset),
                    text.paragraph(offset),
                    "{text:?} at {offset}"
                );
                assert_eq!(document.paragraph_index(offset), text.paragraph_index(offset));
                assert_eq!(
                    document.break_at(offset),
                    text.break_at(offset),
                    "{text:?} at {offset}"
                );
                assert_eq!(document.break_before(offset), text.break_before(offset));
                let paragraph = text.paragraph(offset);
                assert_eq!(document.break_at(paragraph.end), text.break_at(paragraph.end));
                assert_eq!(
                    document.break_before(paragraph.start),
                    text.break_before(paragraph.start)
                );
            }
            for offset in 0..=text.len() {
                assert_eq!(document.floor_char(offset), text.floor_char(offset), "{text:?}");
            }
            for index in 0..12 {
                assert_eq!(
                    document.paragraph_start(index),
                    text.paragraph_start(index),
                    "{text:?}"
                );
            }
        }
    }
}
