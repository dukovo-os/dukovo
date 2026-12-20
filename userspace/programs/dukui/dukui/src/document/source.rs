// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A document as the editing core reads it (`dukui_text::edit::Source`):
//! a paragraph at a time, found by the rope's own index of its lines, so a
//! key typed into a long document reads only the paragraphs it touches.

use std::borrow::Cow;
use std::ops::Range;

use dukui_text::edit::Source;

use super::{TextDocument, break_len};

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
        self.rope.char_to_byte(self.rope.byte_to_char(offset))
    }

    fn break_at(&self, at: usize) -> usize {
        let at = at.min(self.len());
        let line = self.rope.byte_to_line(at);
        let text = self.rope.line(line);
        let gap = break_len(text);
        let end = self.rope.line_to_byte(line) + text.len_bytes() - gap;
        if at == end { gap } else { 0 }
    }

    fn break_before(&self, at: usize) -> usize {
        let at = at.min(self.len());
        let line = self.rope.byte_to_line(at);
        if line == 0 || self.rope.line_to_byte(line) != at {
            return 0;
        }
        break_len(self.rope.line(line - 1))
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
    fn a_document_reads_as_its_text_does() {
        for text in TEXTS {
            let document = TextDocument::from(text);
            assert_eq!(Source::len(&document), text.len());
            // The core never asks inside a carriage return and line feed.
            let inside = |at: usize| text[..at].ends_with('\r') && text[at..].starts_with('\n');
            for offset in (0..=text.len()).filter(|&at| text.is_char_boundary(at) && !inside(at)) {
                assert_eq!(
                    Source::paragraph(&document, offset),
                    text.paragraph(offset),
                    "{text:?} at {offset}"
                );
                assert_eq!(document.paragraph_index(offset), text.paragraph_index(offset));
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
