// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where a cursor shows in a paragraph's layout, the places a cursor stops
//! on a line as it is drawn, left to right, and where a point lands.
//!
//! A cursor is kept in the text's order, as an offset; where it shows
//! depends on which cluster beside it places it. At a soft line break the
//! offset that ends one line starts the next, and where the direction
//! changes the same offset sits at two places on the line. The cursor's
//! affinity says which: the cluster that starts at the offset (downstream)
//! or the one that ends there (upstream).

use std::ops::Range;
use std::sync::Arc;

use dukui_render::geometry::{Point, Rect, Size};

use crate::Laid;
use crate::laid::Cell;

/// Which cluster beside a cursor places it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Affinity {
    /// The cluster that starts at the offset: at a soft line break, the
    /// start of the next line.
    #[default]
    Downstream,
    /// The cluster that ends at the offset: the end of the line before.
    Upstream,
}

/// A cursor's place: an offset of the source and its affinity.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pos {
    pub(crate) offset: usize,
    pub(crate) affinity: Affinity,
}

impl Pos {
    pub(crate) fn downstream(offset: usize) -> Pos {
        Pos { offset, affinity: Affinity::Downstream }
    }

    pub(crate) fn upstream(offset: usize) -> Pos {
        Pos { offset, affinity: Affinity::Upstream }
    }
}

/// A line's top and height, from its layout's top.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    pub(crate) top: f64,
    pub(crate) height: f64,
}

/// A paragraph as the control laid it out, or one of the parts a very long
/// paragraph is laid out in.
#[derive(Clone, Debug)]
pub struct Block {
    /// Its bytes, in the source.
    pub range: Range<usize>,
    /// Its layout, with the composition in it when it holds the cursor.
    pub laid: Arc<Laid>,
    /// Its top left, in the text coordinates.
    pub at: Point,
    /// Which paragraph of the text it is, or is a part of, counted from 0.
    pub paragraph: usize,
    /// Whether its paragraph starts with it, and whether it ends with it.
    pub(crate) starts: bool,
    pub(crate) ends: bool,
    /// The whole paragraph, for a part that lies beside the others on one
    /// line.
    pub(crate) row: Option<Range<usize>>,
    /// Where the composition sits in the laid text, and its length, when
    /// the block holds it.
    pub(crate) spliced: Option<(usize, usize)>,
}

/// The x where a cluster's text starts.
fn leading(cell: &Cell) -> f64 {
    if cell.rtl { cell.x + cell.width } else { cell.x }
}

/// The x where a cluster's text ends.
fn trailing(cell: &Cell) -> f64 {
    if cell.rtl { cell.x } else { cell.x + cell.width }
}

/// The place on a cluster's left edge, in the laid text's offsets.
fn left_edge(cell: &Cell) -> (usize, Affinity) {
    if cell.rtl {
        (cell.range.end, Affinity::Upstream)
    } else {
        (cell.range.start, Affinity::Downstream)
    }
}

/// The place on a cluster's right edge.
fn right_edge(cell: &Cell) -> (usize, Affinity) {
    if cell.rtl {
        (cell.range.start, Affinity::Downstream)
    } else {
        (cell.range.end, Affinity::Upstream)
    }
}

impl Block {
    /// The paragraph `range` of a text with nothing composed in it, the
    /// `paragraph`th, as `laid` at the height `top`: a block for layouts
    /// that cut no paragraph in parts.
    #[must_use]
    pub fn whole(range: Range<usize>, laid: Arc<Laid>, paragraph: usize, top: f64) -> Block {
        let at = Point::new(0.0, top);
        Block { range, laid, at, paragraph, starts: true, ends: true, row: None, spliced: None }
    }

    /// The composition's bytes in the laid text, which are underlined, when
    /// the block holds it.
    #[must_use]
    pub fn composed(&self) -> Option<Range<usize>> {
        self.spliced.map(|(at, len)| at..at + len)
    }

    /// Whether its paragraph starts with it.
    #[must_use]
    pub fn starts_paragraph(&self) -> bool {
        self.starts
    }

    /// The whole paragraph, for a part that lies beside the others on one
    /// line.
    #[must_use]
    pub fn row(&self) -> Option<&Range<usize>> {
        self.row.as_ref()
    }

    /// Whether its paragraph ends with it: a part of a long one may not.
    #[must_use]
    pub fn ends_paragraph(&self) -> bool {
        self.ends
    }

    /// The rectangles that cover the bytes `range` of the source within the
    /// block, in the text coordinates: none for bytes outside it.
    #[must_use]
    pub fn rects(&self, range: Range<usize>) -> Vec<Rect> {
        let within = |at: usize| self.local(at.clamp(self.range.start, self.range.end));
        self.laid
            .range_rects(within(range.start)..within(range.end))
            .into_iter()
            .map(|rect| self.placed(rect))
            .collect()
    }

    /// The letter at `at`, in the text coordinates, as the byte of the
    /// source it starts at and its place: none beside the text.
    #[must_use]
    pub fn over(&self, at: Point) -> Option<(usize, Rect)> {
        let point = Point::new(at.x - self.at.x, at.y - self.at.y);
        self.laid.cells.iter().find_map(|cell| {
            let line = &self.laid.lines[cell.line];
            let rect = Rect::new(Point::new(cell.x, line.top), Size::new(cell.width, line.height));
            rect.contains(point).then(|| (self.source(cell.range.start), self.placed(rect)))
        })
    }

    /// `rect` of the layout, in the text coordinates.
    fn placed(&self, rect: Rect) -> Rect {
        Rect::new(Point::new(rect.origin.x + self.at.x, rect.origin.y + self.at.y), rect.size)
    }

    /// The bottom of the block, in the text coordinates.
    #[must_use]
    pub fn bottom(&self) -> f64 {
        self.at.y + self.laid.size().height
    }

    /// Whether the paragraph goes right to left.
    pub(crate) fn rtl(&self) -> bool {
        self.laid.right_to_left()
    }

    /// `offset` of the source in the laid text: before the composition
    /// when at the cursor that holds it.
    #[must_use]
    pub fn local(&self, offset: usize) -> usize {
        let local = offset.clamp(self.range.start, self.range.end) - self.range.start;
        match self.spliced {
            Some((at, len)) if local > at => local + len,
            _ => local,
        }
    }

    /// An offset of the laid text in the source: the cursor for one in
    /// the composition.
    #[must_use]
    pub fn source(&self, local: usize) -> usize {
        let local = match self.spliced {
            Some((at, _)) if local <= at => local,
            Some((at, len)) if local < at + len => at,
            Some((_, len)) => local - len,
            None => local,
        };
        self.range.start + local.min(self.range.len())
    }

    /// How many lines it has: one at least.
    pub(crate) fn lines(&self) -> usize {
        self.laid.lines.len().max(1)
    }

    /// Line `line`'s top and height.
    pub(crate) fn line(&self, line: usize) -> Shape {
        self.laid.lines.get(line).map_or(
            Shape { top: 0.0, height: self.laid.size.height },
            |shape| Shape { top: shape.top, height: shape.height },
        )
    }

    /// The bytes of the source line `line` holds: the whole paragraph's for
    /// a part of one that is all on one line.
    pub(crate) fn line_range(&self, line: usize) -> Range<usize> {
        if let Some(row) = &self.row {
            return row.clone();
        }
        self.laid.lines.get(line).map_or(self.range.clone(), |shape| {
            self.source(shape.range.start)..self.source(shape.range.end)
        })
    }

    /// The line at height `y` of the text coordinates: the first above
    /// the paragraph, the last below it.
    pub(crate) fn line_at(&self, y: f64) -> usize {
        let y = y - self.at.y;
        let lines = &self.laid.lines;
        lines
            .iter()
            .position(|line| y < line.top + line.height)
            .unwrap_or(lines.len().saturating_sub(1))
    }

    /// The line and x where a cursor at `pos` shows.
    pub(crate) fn place(&self, pos: Pos) -> (usize, f64) {
        self.place_local(self.local(pos.offset), pos.affinity)
    }

    /// The line and x where a cursor at `local`, an offset of the laid
    /// text, shows.
    pub(crate) fn place_local(&self, local: usize, affinity: Affinity) -> (usize, f64) {
        let (line, x) = self.laid_place(local, affinity);
        (line, x + self.at.x)
    }

    /// The line and x of [`place_local`](Block::place_local), from the
    /// layout's left.
    fn laid_place(&self, local: usize, affinity: Affinity) -> (usize, f64) {
        let cells = &self.laid.cells;
        let starting = || {
            cells
                .iter()
                .find(|cell| cell.range.start == local)
                .map(|cell| (cell.line, leading(cell)))
        };
        let ending = || {
            cells
                .iter()
                .find(|cell| cell.range.end == local)
                .map(|cell| (cell.line, trailing(cell)))
        };
        let found = match affinity {
            Affinity::Downstream => starting().or_else(ending),
            Affinity::Upstream => ending().or_else(starting),
        };
        found
            .or_else(|| {
                cells
                    .iter()
                    .find(|cell| cell.range.start < local && local < cell.range.end)
                    .map(|cell| (cell.line, leading(cell)))
            })
            .unwrap_or_else(|| {
                let lines = &self.laid.lines;
                let line = lines
                    .iter()
                    .position(|line| line.range.start <= local && local < line.range.end)
                    .unwrap_or(lines.len().saturating_sub(1));
                (line, self.laid.line_starts.get(line).copied().unwrap_or(0.0))
            })
    }

    /// The places a cursor stops on line `line`, left to right, each with
    /// its x: one at each edge of each cluster. Where two clusters meet,
    /// the place is the one that typing there extends: the cluster in the
    /// paragraph's direction where the direction changes, and the start
    /// of the cluster after in the text's order where it does not.
    pub(crate) fn stops(&self, line: usize) -> Vec<(f64, Pos)> {
        let cells: Vec<&Cell> = self.laid.cells.iter().filter(|cell| cell.line == line).collect();
        let left = self.at.x;
        let pos =
            |(local, affinity): (usize, Affinity)| Pos { offset: self.source(local), affinity };
        let (Some(first), Some(last)) = (cells.first(), cells.last()) else {
            let start = self.laid.lines.get(line).map_or(0, |shape| shape.range.start);
            let x = self.laid.line_starts.get(line).copied().unwrap_or(0.0);
            return vec![(left + x, Pos::downstream(self.source(start)))];
        };
        let rtl = self.rtl();
        let mut stops = Vec::with_capacity(cells.len() + 1);
        stops.push((left + first.x, pos(left_edge(first))));
        for pair in cells.windows(2) {
            let (before, after) = (pair[0], pair[1]);
            let place = if before.rtl != after.rtl {
                if before.rtl == rtl { right_edge(before) } else { left_edge(after) }
            } else if before.rtl {
                right_edge(before)
            } else {
                left_edge(after)
            };
            stops.push((left + after.x, pos(place)));
        }
        stops.push((left + last.x + last.width, pos(right_edge(last))));
        stops
    }

    /// The place on line `line` nearest `x`.
    pub(crate) fn hit(&self, x: f64, line: usize) -> Pos {
        let stops = self.stops(line);
        let mut best = stops[0];
        for stop in &stops[1..] {
            if (stop.0 - x).abs() < (best.0 - x).abs() {
                best = *stop;
            }
        }
        best.1
    }

    /// The mark that shows the paragraph's line break selected: a narrow
    /// box at its last line's end, `share` of the line's height wide.
    pub(crate) fn break_mark(&self, share: f64) -> Rect {
        let (line, x) = self.place_local(self.local(self.range.end), Affinity::Upstream);
        let shape = self.line(line);
        let width = shape.height * share;
        let left = if self.rtl() { x - width } else { x };
        Rect::new(Point::new(left, self.at.y + shape.top), Size::new(width, shape.height))
    }
}
