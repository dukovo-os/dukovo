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

/// A paragraph as the control laid it out.
pub(crate) struct Para {
    /// The paragraph, in the source.
    pub(crate) range: Range<usize>,
    pub(crate) laid: Arc<Laid>,
    /// Its top, in the text coordinates.
    pub(crate) top: f64,
    /// Where the composition sits in the laid text, and its length, when
    /// the paragraph holds it.
    spliced: Option<(usize, usize)>,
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

impl Para {
    /// `composition` is the primary cursor and the composition's length,
    /// while an input method composes.
    pub(crate) fn new(
        range: Range<usize>,
        laid: Arc<Laid>,
        top: f64,
        composition: Option<(usize, usize)>,
    ) -> Para {
        let spliced = composition
            .filter(|&(head, _)| range.start <= head && head <= range.end)
            .map(|(head, len)| (head - range.start, len));
        Para { range, laid, top, spliced }
    }

    /// Whether the paragraph goes right to left.
    pub(crate) fn rtl(&self) -> bool {
        self.laid.right_to_left()
    }

    /// `offset` of the source in the laid text: before the composition
    /// when at the cursor that holds it.
    pub(crate) fn local(&self, offset: usize) -> usize {
        let local = offset.clamp(self.range.start, self.range.end) - self.range.start;
        match self.spliced {
            Some((at, len)) if local > at => local + len,
            _ => local,
        }
    }

    /// An offset of the laid text in the source: the cursor for one in
    /// the composition.
    pub(crate) fn source(&self, local: usize) -> usize {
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

    /// The bytes of the source line `line` holds.
    pub(crate) fn line_range(&self, line: usize) -> Range<usize> {
        self.laid.lines.get(line).map_or(self.range.clone(), |shape| {
            self.source(shape.range.start)..self.source(shape.range.end)
        })
    }

    /// The line at height `y` of the text coordinates: the first above
    /// the paragraph, the last below it.
    pub(crate) fn line_at(&self, y: f64) -> usize {
        let y = y - self.top;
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
        let pos =
            |(local, affinity): (usize, Affinity)| Pos { offset: self.source(local), affinity };
        let (Some(first), Some(last)) = (cells.first(), cells.last()) else {
            let start = self.laid.lines.get(line).map_or(0, |shape| shape.range.start);
            let x = self.laid.line_starts.get(line).copied().unwrap_or(0.0);
            return vec![(x, Pos::downstream(self.source(start)))];
        };
        let rtl = self.rtl();
        let mut stops = Vec::with_capacity(cells.len() + 1);
        stops.push((first.x, pos(left_edge(first))));
        for pair in cells.windows(2) {
            let (before, after) = (pair[0], pair[1]);
            let place = if before.rtl != after.rtl {
                if before.rtl == rtl { right_edge(before) } else { left_edge(after) }
            } else if before.rtl {
                right_edge(before)
            } else {
                left_edge(after)
            };
            stops.push((after.x, pos(place)));
        }
        stops.push((last.x + last.width, pos(right_edge(last))));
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
        Rect::new(Point::new(left, self.top + shape.top), Size::new(width, shape.height))
    }
}
