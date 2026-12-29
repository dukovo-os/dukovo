// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `print::Text`: a document's words on pages.
//!
//! Every line is as high as the style says, whatever fonts it needs, so
//! where a page ends is a division once the lines of each paragraph are
//! counted. They are counted from the start as far as a page needs, a block
//! of paragraphs at a time on all of the pool's threads, and a page lays out
//! again only the paragraphs it shows: the first page of a long book is
//! there at once, and the rest costs four bytes a paragraph.

use std::cell::RefCell;
use std::ops::Range;

use dukui_render::geometry::Point;
use dukui_render::paper::Tag;
use dukui_text::{Options, TextStyle};
use dukui_tokens::Token;

use super::PrintJob;
use super::paper::Paper;
use crate::document::TextDocument;
use crate::par::prelude::*;
use crate::render::Painter;
use crate::text::Text as Words;

/// The size of the words, in points.
const SIZE: f32 = 11.0;

/// What a tab at the start of a line or in it stands as.
const TAB: &str = "    ";

/// How many paragraphs are laid out together to count their lines, and how
/// many of them by one thread at a time.
const BLOCK: usize = 1024;
const PIECE: usize = 128;

/// Prints a [`TextDocument`], its paragraphs flowing from page to page, with
/// the number of each page at its foot.
///
/// ```
/// use dukui::prelude::*;
/// use dukui::{TextDocument, pdf, print};
///
/// let note = TextDocument::from("Eggs\nFlour\nA lemon".to_owned());
/// let job = print::Text::new(&note).name(Text::data("Shopping"));
/// assert!(pdf::write(&job, &Paper::A4)?.starts_with(b"%PDF"));
/// # Ok::<(), pdf::Error>(())
/// ```
#[derive(Debug)]
pub struct Text {
    document: TextDocument,
    /// How many paragraphs there are up to the last with words in it.
    paragraphs: usize,
    name: Words,
    style: TextStyle,
    counted: RefCell<Counted>,
}

/// How many lines the paragraphs take on one paper.
#[derive(Debug, Default)]
struct Counted {
    room: [u64; 3],
    /// The number of each paragraph's first line, and of the line after the
    /// last paragraph counted so far.
    first: Vec<u32>,
}

impl Text {
    /// The words of `document` as they are now.
    #[must_use]
    pub fn new(document: &TextDocument) -> Text {
        let mut paragraphs = document.lines().len();
        while paragraphs > 0
            && document.line(paragraphs - 1).is_none_or(|line| line.trim().is_empty())
        {
            paragraphs -= 1;
        }
        Text {
            document: document.clone(),
            paragraphs,
            name: Words::data(""),
            style: TextStyle::body().size(SIZE),
            counted: RefCell::default(),
        }
    }

    /// The name the PDF has as its title, in place of the window's title.
    #[must_use]
    pub fn name(mut self, name: impl Into<Words>) -> Text {
        self.name = name.into();
        self
    }

    /// In `style` in place of the body text's, such as
    /// [`TextStyle::mono`] for a program's source.
    #[must_use]
    pub fn style(mut self, style: TextStyle) -> Text {
        self.style = style;
        self.counted = RefCell::default();
        self
    }

    fn paragraph(&self, number: usize) -> String {
        let line = self.document.line(number).unwrap_or_default();
        if line.contains('\t') { line.replace('\t', TAB) } else { line.into_owned() }
    }

    fn line_height(&self) -> f64 {
        f64::from(self.style.line_height()).max(1.0)
    }

    /// How many lines a page of `paper` has.
    fn lines_a_page(&self, paper: &Paper) -> usize {
        // A sliver less than a line is a rounding of the paper's size.
        ((paper.printable().height() / self.line_height() + 1e-6) as usize).max(1)
    }

    fn options(paper: &Paper) -> Options {
        let kit = paper.kit();
        Options { direction: kit.direction(), language: kit.language(), ..Options::default() }
    }

    /// Counts the lines of the paragraphs from the first on, until line
    /// `line` is among them or all are counted.
    fn count_to(&self, line: usize, paper: &Paper) {
        let mut counted = self.counted.borrow_mut();
        if counted.room != paper.room() || counted.first.is_empty() {
            *counted = Counted { room: paper.room(), first: vec![0] };
        }
        let (options, style) = (Text::options(paper), &self.style);
        let width = Some(paper.printable().width());
        while counted.first.len() <= self.paragraphs
            && counted.first.last().is_none_or(|last| *last as usize <= line)
        {
            let from = counted.first.len() - 1;
            let block: Vec<String> = (from..self.paragraphs.min(from + BLOCK))
                .map(|paragraph| self.paragraph(paragraph))
                .collect();
            let lines: Vec<Vec<u32>> = block
                .par_chunks(PIECE)
                .map(|piece| {
                    let paper = paper.beside();
                    let count = |text: &String| {
                        if text.is_empty() {
                            return 1;
                        }
                        let options = options.for_paragraph(text);
                        let laid = paper.lay_out(text, style, &options, width);
                        u32::try_from(laid.line_count()).unwrap_or(u32::MAX).max(1)
                    };
                    piece.iter().map(count).collect()
                })
                .collect();
            for lines in lines.into_iter().flatten() {
                let last = counted.first.last().copied().unwrap_or(0);
                counted.first.push(last.saturating_add(lines));
            }
        }
    }

    /// The paragraphs with a line in `lines`, each with those of its own
    /// lines that are and where they come among `lines`.
    fn found(&self, lines: Range<usize>) -> Vec<(usize, Range<usize>, usize)> {
        let counted = self.counted.borrow();
        let first = &counted.first;
        let start = first.partition_point(|line| *line as usize <= lines.start).saturating_sub(1);
        first[start..]
            .windows(2)
            .enumerate()
            .map(|(index, own)| (start + index, own[0] as usize..own[1] as usize))
            .take_while(|(_, own)| own.start < lines.end)
            .map(|(paragraph, own)| {
                let from = own.start.max(lines.start);
                let to = own.end.min(lines.end);
                (paragraph, from - own.start..to - own.start, from - lines.start)
            })
            .collect()
    }
}

impl PrintJob for Text {
    fn name(&self) -> Words {
        self.name.clone()
    }

    fn pages(&self, paper: &Paper) -> usize {
        self.count_to(usize::MAX, paper);
        let lines = self.counted.borrow().first.last().map_or(0, |line| *line as usize);
        lines.div_ceil(self.lines_a_page(paper)).max(1)
    }

    fn draw(&self, page: usize, painter: &mut Painter<'_>, paper: &Paper) {
        let lines = self.lines_a_page(paper);
        let shown = page * lines..(page + 1) * lines;
        self.count_to(shown.end, paper);
        let area = paper.printable();
        let options = Text::options(paper);
        for (paragraph, own, at) in self.found(shown) {
            let text = self.paragraph(paragraph);
            if text.trim().is_empty() {
                continue;
            }
            let options = options.for_paragraph(&text);
            let laid = paper.lay_out(&text, &self.style, &options, Some(area.width()));
            let top = area.top() + at as f64 * self.line_height();
            painter.tagged(Tag::Paragraph, Some(paragraph as u64), |painter| {
                let at = Point::new(area.left(), top);
                laid.draw_lines(painter, own, at, paper.ink(Token::Text));
            });
        }
    }

    fn numbered(&self) -> bool {
        true
    }
}

#[cfg(test)]
impl Text {
    /// How many paragraphs were counted so far.
    pub(super) fn counted(&self) -> usize {
        self.counted.borrow().first.len().saturating_sub(1)
    }
}
