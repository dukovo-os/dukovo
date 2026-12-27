// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A text laid out: its size and lines, the glyph runs the renderer
//! draws, and where each cluster went, for marks, the caret and the
//! accessibility tree. Every length is in logical pixels, from the text's
//! top left.

use std::iter;
use std::mem::size_of;
use std::ops::Range;
use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{self, Point, Rect, Size, Transform, Vector};
use dukui_render::glyph::{Antialias, Glyph, GlyphRun};
use dukui_render::painter::Painter;
use dukui_render::stroke::StrokeStyle;
#[cfg(feature = "testing")]
use dukui_render::words::Words;
use icu_segmenter::options::WordBreakInvariantOptions;
use icu_segmenter::{GraphemeClusterSegmenter, WordSegmenter};

use crate::setting::ELLIPSIS;

/// How far the top of an underline is below the baseline.
const UNDER: f64 = 2.0;

/// How far down its line what strikes a text out is.
const STRUCK_AT: f64 = 0.55;

/// A text laid out for a width, as [`crate::Shaper::layout`] gives it.
#[derive(Debug)]
pub struct Laid {
    text: Arc<str>,
    pub(crate) size: Size,
    pub(crate) first_baseline: f64,
    pub(crate) truncated: bool,
    pub(crate) runs: Vec<(GlyphRun, Point)>,
    /// What each run draws of the text, for a page.
    pub(crate) spelling: Vec<Spelling>,
    pub(crate) lines: Vec<Line>,
    /// Each cluster drawn, line by line, left to right.
    pub(crate) cells: Vec<Cell>,
    /// Where each line's first cluster is drawn, which places the caret
    /// on a line with none.
    pub(crate) line_starts: Vec<f64>,
    /// Whether its paragraphs go right to left.
    pub(crate) right_to_left: bool,
    /// How many glyphs the runs hold, which `GlyphRun` keeps to itself.
    pub(crate) glyphs: usize,
    /// Each run's family, which tests check fallback by.
    #[cfg(test)]
    pub(crate) families: Vec<Arc<str>>,
    /// Its size in logical pixels an em and its weight, which a check of
    /// its contrast reads.
    #[cfg(feature = "testing")]
    pub(crate) letters: (f32, u16),
}

/// A line of a laid-out text.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// The bytes of the text the line holds, those trimmed away included.
    pub range: Range<usize>,
    /// Its top, from the text's.
    pub top: f64,
    /// Its baseline, from the text's top.
    pub baseline: f64,
    /// Its height.
    pub height: f64,
}

/// Where a cluster was drawn.
#[derive(Clone, Debug)]
pub(crate) struct Cell {
    pub(crate) range: Range<usize>,
    /// Its line, in `Laid::lines`.
    pub(crate) line: usize,
    /// Its left edge.
    pub(crate) x: f64,
    pub(crate) width: f64,
    /// Whether its run goes right to left, so its text starts at its
    /// right edge.
    pub(crate) rtl: bool,
    /// How many glyphs draw it, with the clusters that are one ligature
    /// with it, which come after it and have none.
    pub(crate) glyphs: u32,
    /// Whether it goes on the ligature before it.
    pub(crate) joined: bool,
}

/// What a run of glyphs draws: some of the clusters, and an ellipsis.
#[derive(Clone, Debug, Default)]
pub(crate) struct Spelling {
    /// Its clusters, in [`Laid::cells`].
    pub(crate) cells: Range<usize>,
    /// The first glyph of the ellipsis that stands for what was trimmed,
    /// and how many it has.
    pub(crate) dots: Option<(usize, usize)>,
}

impl Laid {
    pub(crate) fn new(text: Arc<str>) -> Laid {
        Laid {
            text,
            size: Size::default(),
            first_baseline: 0.0,
            truncated: false,
            runs: Vec::new(),
            spelling: Vec::new(),
            lines: Vec::new(),
            cells: Vec::new(),
            line_starts: Vec::new(),
            right_to_left: false,
            glyphs: 0,
            #[cfg(test)]
            families: Vec::new(),
            #[cfg(feature = "testing")]
            letters: (0.0, 0),
        }
    }

    /// The width of its widest line, without the spaces that end a line,
    /// and the height of its lines.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// The first line's baseline, from the top, for aligning text by its
    /// baseline.
    #[must_use]
    pub fn first_baseline(&self) -> f64 {
        self.first_baseline
    }

    /// Whether the text was trimmed, and an ellipsis drawn.
    #[must_use]
    pub fn truncated(&self) -> bool {
        self.truncated
    }

    /// The glyph runs, each with its origin: its left edge on its
    /// baseline. A run's glyphs are placed from its origin.
    #[must_use]
    pub fn runs(&self) -> &[(GlyphRun, Point)] {
        &self.runs
    }

    /// The lines, top to bottom.
    #[must_use]
    pub fn lines(&self) -> &[Line] {
        &self.lines
    }

    /// The text laid out.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether its paragraphs go right to left, as its options said.
    #[must_use]
    pub fn right_to_left(&self) -> bool {
        self.right_to_left
    }

    /// Draws the text with its top left at `origin`, in `color`, smoothed
    /// by `antialias`: gray by default, LCD where the window's look asks
    /// for it and the painter can draw it right (section 36.2).
    pub fn paint(
        &self,
        painter: &mut Painter<'_>,
        origin: Point,
        color: Color,
        antialias: Antialias,
    ) {
        self.paint_lines(painter, 0..self.lines.len(), origin, color, antialias);
    }

    /// Draws only the lines `lines`, each where [`paint`](Self::paint) draws
    /// it, for a text that goes on over the end of a page.
    pub fn paint_lines(
        &self,
        painter: &mut Painter<'_>,
        lines: Range<usize>,
        origin: Point,
        color: Color,
        antialias: Antialias,
    ) {
        let all = lines.start == 0 && lines.end >= self.lines.len() && !painter.for_paper();
        // A page has none of the text that another page shows.
        let view = painter.visible();
        let in_view = |number: usize| {
            self.lines.get(self.line_of(number)).is_none_or(|line| {
                let middle = origin.y + line.top + line.height / 2.0;
                (view.top()..view.bottom()).contains(&middle)
            })
        };
        let draw = |painter: &mut Painter<'_>| {
            for (number, (run, at)) in self.runs.iter().enumerate() {
                if !(all || lines.contains(&self.line_of(number)) && in_view(number)) {
                    continue;
                }
                let by = Vector::new(origin.x + at.x, origin.y + at.y);
                painter.transform(Transform::translate(by), |painter| {
                    if painter.for_paper() {
                        painter.glyphs(&self.spelled(number), color, antialias);
                    } else {
                        painter.glyphs(run, color, antialias);
                    }
                });
            }
        };
        #[cfg(feature = "testing")]
        painter.words(|to_scene| crate::words::of(self, origin, to_scene), draw);
        #[cfg(not(feature = "testing"))]
        draw(painter);
    }

    /// The line the run `number` is on. One of nothing but an ellipsis ends
    /// the text.
    fn line_of(&self, number: usize) -> usize {
        let cells = &self.spelling[number].cells;
        let first = self.cells.get(cells.start).filter(|_| !cells.is_empty());
        first.map_or(self.lines.len().saturating_sub(1), |cell| cell.line)
    }

    /// The run `number` with the letters its glyphs stand for.
    fn spelled(&self, number: usize) -> GlyphRun {
        let (run, _) = &self.runs[number];
        let spelling = &self.spelling[number];
        let mut of: Vec<Range<usize>> = Vec::new();
        let mut cells = self.cells[spelling.cells.clone()].iter().peekable();
        while let Some(cell) = cells.next() {
            let mut range = cell.range.clone();
            while let Some(more) = cells.next_if(|cell| cell.joined) {
                range = range.start.min(more.range.start)..range.end.max(more.range.end);
            }
            of.extend(iter::repeat_n(range, cell.glyphs as usize));
        }
        let mut text = Arc::clone(&self.text);
        if let Some((first, count)) = spelling.dots {
            let dots = text.len()..text.len() + ELLIPSIS.len();
            of.splice(first..first, iter::repeat_n(dots, count));
            text = format!("{text}{ELLIPSIS}").into();
        }
        run.clone().standing_for(text, of)
    }

    /// Strikes `range` out: a line of `color`, a point high, through the
    /// middle of its letters, with the text's top left at `origin`. It is a
    /// part of the words, and not what is behind them.
    pub fn strike(
        &self,
        painter: &mut Painter<'_>,
        origin: Point,
        range: Range<usize>,
        color: Color,
    ) {
        let draw = |painter: &mut Painter<'_>| {
            for rect in self.range_rects(range) {
                let middle = origin.y + rect.top() + rect.height() * STRUCK_AT;
                let from = Point::new(origin.x + rect.left(), middle);
                let line = geometry::Line::new(from, Point::new(origin.x + rect.right(), middle));
                painter.stroke(&line, color, &StrokeStyle::new(1.0));
            }
        };
        #[cfg(feature = "testing")]
        painter.words(
            |to_scene| Words { lines: Vec::new(), ..crate::words::of(self, origin, to_scene) },
            draw,
        );
        #[cfg(not(feature = "testing"))]
        draw(painter);
    }

    /// Draws the text likewise, with each of `parts`, byte ranges of the
    /// text in order and apart, in the color beside it.
    pub fn paint_parts(
        &self,
        painter: &mut Painter<'_>,
        origin: Point,
        color: Color,
        parts: &[(Range<usize>, Color)],
        antialias: Antialias,
    ) {
        // The stretches of clusters in one color, line by line and left to
        // right, as the clusters are.
        let mut places: Vec<(usize, f64, f64, Color)> = Vec::new();
        for cell in &self.cells {
            let at = parts.partition_point(|(range, _)| range.end <= cell.range.start);
            let part = parts.get(at).filter(|(range, _)| range.start < cell.range.end);
            let Some((_, color)) = part else { continue };
            let right = cell.x + cell.width;
            match places.last_mut() {
                // Cells meet where the one before ends, give or take the
                // rounding of `f32` pens.
                Some((line, _, end, last))
                    if *line == cell.line && last == color && (*end - cell.x).abs() < 1e-3 =>
                {
                    *end = right;
                }
                _ => places.push((cell.line, cell.x, right, *color)),
            }
        }
        for (run, at) in &self.runs {
            // A run stands on the baseline of its line.
            let line = self.lines.partition_point(|line| line.baseline < at.y - 1.0);
            let first = places.partition_point(|(of, ..)| *of < line);
            let here = &places[first..places.partition_point(|(of, ..)| *of <= line)];
            let of = |glyph: &Glyph| {
                // Half a point in, for what stands on the edge of two.
                let x = at.x + f64::from(glyph.x) + 0.5;
                let place = here.get(here.partition_point(|(_, _, right, _)| *right <= x));
                place.filter(|(_, left, ..)| *left <= x).map_or(color, |(.., color)| *color)
            };
            let by = Vector::new(origin.x + at.x, origin.y + at.y);
            painter.transform(Transform::translate(by), |painter| {
                for (color, piece) in run.cut_by(of) {
                    painter.glyphs(&piece, color, antialias);
                }
            });
        }
    }

    /// The rectangles that cover the clusters of `range`, a byte range of
    /// the text, one for each stretch of neighboring clusters on a line:
    /// right-to-left text inside left-to-right text gives several. Bytes
    /// trimmed away have none.
    #[must_use]
    pub fn range_rects(&self, range: Range<usize>) -> Vec<Rect> {
        self.stretches(range).into_iter().map(|(_, rect)| rect).collect()
    }

    /// The lines that underline `range`, one for each of the rectangles of
    /// [`range_rects`](Self::range_rects): a point high, under the baseline.
    #[must_use]
    pub fn underlines(&self, range: Range<usize>) -> Vec<Rect> {
        let under = |(line, rect): (usize, Rect)| {
            // Within the line, for one with little room under its letters.
            let line = &self.lines[line];
            let top = (line.baseline + UNDER).min(line.top + line.height - 1.0);
            Rect::new(Point::new(rect.left(), top), Size::new(rect.width(), 1.0))
        };
        self.stretches(range).into_iter().map(under).collect()
    }

    /// The rectangles of [`range_rects`](Self::range_rects), each with its
    /// line.
    fn stretches(&self, range: Range<usize>) -> Vec<(usize, Rect)> {
        let mut rects: Vec<(usize, Rect)> = Vec::new();
        // The cells are in the order of their lines, and those are in the
        // order of the text: a text of many links asks for each of them.
        let first = self.lines.partition_point(|line| line.range.end <= range.start);
        let first = self.cells.partition_point(|cell| cell.line < first);
        let within = |cell: &&Cell| self.lines[cell.line].range.start < range.end;
        for cell in self.cells[first..].iter().take_while(within) {
            if cell.range.start >= range.end || range.start >= cell.range.end {
                continue;
            }
            // Cells meet where the one before ends, give or take the
            // rounding of `f32` pens.
            if let Some((line, rect)) = rects.last_mut()
                && *line == cell.line
                && (rect.origin.x + rect.size.width - cell.x).abs() < 1e-3
            {
                rect.size.width += cell.width;
                continue;
            }
            let line = &self.lines[cell.line];
            let rect = Rect::new(Point::new(cell.x, line.top), Size::new(cell.width, line.height));
            rects.push((cell.line, rect));
        }
        rects
    }

    /// Where each character, as a person sees one (a grapheme cluster),
    /// ends: byte offsets of the whole text, in order.
    #[must_use]
    pub fn character_ends(&self) -> Vec<usize> {
        GraphemeClusterSegmenter::new().segment_str(&self.text).skip(1).collect()
    }

    /// Where each word starts, by Unicode's word boundaries (UAX 29): byte
    /// offsets of the whole text at the start of each run of letters or
    /// digits.
    #[must_use]
    pub fn word_starts(&self) -> Vec<usize> {
        let words =
            WordSegmenter::new_for_non_complex_scripts(WordBreakInvariantOptions::default());
        let mut starts = Vec::new();
        let mut start = 0;
        for (end, kind) in words.segment_str(&self.text).iter_with_word_type().skip(1) {
            if kind.is_word_like() {
                starts.push(start);
            }
            start = end;
        }
        starts
    }

    /// About how many bytes the layout holds, for the cache's budget.
    pub(crate) fn bytes(&self) -> usize {
        size_of::<Laid>()
            + self.text.len()
            + self.glyphs * size_of::<Glyph>()
            + self.runs.len() * (size_of::<(GlyphRun, Point)>() + size_of::<Spelling>())
            + self.lines.len() * size_of::<Line>()
            + self.cells.len() * size_of::<Cell>()
            + self.line_starts.len() * size_of::<f64>()
    }
}
