// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The reduction: a series with more items than the chart has columns of
//! pixels, as the few that draw the same picture (section 36.7 of the
//! design).
//!
//! A line keeps the first, the last, the lowest and the highest item of each
//! column, bars narrower than a pixel become one bar for each column, and a
//! hundred thousand points or more are counted into a grid.

use std::ops::Range;

use dukui_render::geometry::Size;

use super::mark::Shape;
use super::model::{Model, Series};
use super::scale::Extent;

/// How many items of a line stand for one column.
const PER_COLUMN: usize = 4;

/// The number of points from which they are drawn as a density.
pub(super) const DENSE: usize = 100_000;

/// An item of a line or an area: where it is, and from where to where the
/// area goes there. A line has its value for both.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Dot {
    pub(super) along: f64,
    pub(super) low: f64,
    pub(super) high: f64,
}

/// The size of a cell of a density.
pub(super) const CELL: f64 = 3.0;

/// What a chart's series are cut to: what its axes run over in how many
/// pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Cut {
    pub(super) along: Extent,
    pub(super) up: Extent,
    pub(super) up_end: Extent,
    /// The size of the plot, in logical pixels, and its scale.
    pub(super) size: Size,
    pub(super) scale: f64,
    pub(super) flat: bool,
}

/// A series cut to the pixels of the plot.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Drawn {
    Runs(Vec<Vec<Dot>>),
    Blocks(Vec<Block>),
    /// The count of points in each cell of a grid of so many columns, and
    /// the most in any.
    Density(Vec<u32>, usize, u32),
}

impl Cut {
    /// Every series of `model`, cut.
    pub(super) fn all(&self, model: &Model) -> Vec<Drawn> {
        model.series.iter().map(|series| self.one(series)).collect()
    }

    fn one(&self, series: &Series) -> Drawn {
        let length = if self.flat { self.size.height } else { self.size.width };
        let columns = (length * self.scale).max(1.0) as usize;
        let up = if series.on_end { &self.up_end } else { &self.up };
        match series.shape {
            Shape::Line | Shape::Area => Drawn::Runs(line(series, &self.along, up, columns)),
            Shape::Point if series.len() > DENSE => {
                let cells = |length: f64| ((length / CELL).ceil() as usize).max(1);
                let grid = (cells(self.size.width), cells(self.size.height));
                let (cells, most) = density(series, &self.along, up, grid);
                Drawn::Density(cells, grid.0, most)
            }
            // Points and squares at one place stand over one another.
            Shape::Point | Shape::Rect => Drawn::Blocks(blocks(series, &self.along, usize::MAX)),
            _ => Drawn::Blocks(blocks(series, &self.along, columns)),
        }
    }
}

/// The steps of `series` within `extent`, with one more on each side, which
/// a line comes from and goes to.
pub(super) fn seen(series: &Series, extent: &Extent) -> Range<usize> {
    let first = series.first_from(extent.low).saturating_sub(1);
    let mut last = series.first_from(extent.high);
    while last < series.len() && series.along(last) == extent.high {
        last += 1;
    }
    first..(last + 1).min(series.len())
}

/// What a column of a line has so far.
#[derive(Clone, Copy)]
struct Column {
    place: i64,
    first: (usize, Dot),
    last: (usize, Dot),
    lowest: (usize, Dot),
    highest: (usize, Dot),
}

impl Column {
    fn of(place: i64, step: usize, dot: Dot) -> Column {
        let only = (step, dot);
        Column { place, first: only, last: only, lowest: only, highest: only }
    }

    fn take(&mut self, step: usize, dot: Dot) {
        self.last = (step, dot);
        if dot.high < self.lowest.1.high {
            self.lowest = (step, dot);
        }
        if dot.high > self.highest.1.high {
            self.highest = (step, dot);
        }
    }

    /// Its items, once each, in their order.
    fn put_into(&self, run: &mut Vec<Dot>) {
        let mut items = [self.first, self.lowest, self.highest, self.last];
        items.sort_by_key(|(step, _)| *step);
        let mut before = None;
        for (step, dot) in items {
            if before != Some(step) {
                run.push(dot);
            }
            before = Some(step);
        }
    }
}

/// The line through `series` within `extent`, for a width of `columns`
/// pixels, in the runs that its gaps make of it. A value that has no place
/// on the scale `up` is a gap too.
pub(super) fn line(series: &Series, extent: &Extent, up: &Extent, columns: usize) -> Vec<Vec<Dot>> {
    let steps = seen(series, extent);
    if up.log {
        let dot = |step: usize| {
            let (low, high) = series.low_high(step);
            // An area by powers has no zero to stand on.
            let high = if high > 0.0 { high } else { f64::NAN };
            Dot { along: series.along(step), low: low.max(up.low), high }
        };
        return runs(steps, dot, series.gap_after, extent, columns);
    }
    match series.plain() {
        Some((along, value)) => {
            let bar = |step: usize| {
                let at = value[step];
                Dot { along: along[step], low: if series.fills() { 0.0 } else { at }, high: at }
            };
            runs(steps, bar, series.gap_after, extent, columns)
        }
        None => {
            let dot = |step: usize| {
                let (low, high) = series.low_high(step);
                Dot { along: series.along(step), low, high }
            };
            runs(steps, dot, series.gap_after, extent, columns)
        }
    }
}

fn runs(
    steps: Range<usize>,
    dot: impl Fn(usize) -> Dot,
    gap_after: Option<f64>,
    extent: &Extent,
    columns: usize,
) -> Vec<Vec<Dot>> {
    let whole = steps.len() <= columns.saturating_mul(PER_COLUMN);
    let wide = columns.max(1) as f64;
    let longest = gap_after.unwrap_or(f64::INFINITY);
    let mut runs = Vec::new();
    let mut run: Vec<Dot> = Vec::new();
    let mut column: Option<Column> = None;
    let mut before = f64::NAN;
    for step in steps {
        let dot = dot(step);
        let gap = dot.high.is_nan() || dot.along - before > longest;
        if gap {
            if let Some(column) = column.take() {
                column.put_into(&mut run);
            }
            if !run.is_empty() {
                runs.push(std::mem::take(&mut run));
            }
        }
        before = dot.along;
        if dot.high.is_nan() {
            continue;
        }
        if whole {
            run.push(dot);
            continue;
        }
        // An item on either side of the view is in a column of its own.
        let across = extent.fraction(dot.along) * wide;
        // `floor` is a call for each of a million items on some machines.
        let place = across as i64 - i64::from(across < 0.0);
        match &mut column {
            Some(column) if column.place == place => column.take(step, dot),
            _ => {
                if let Some(done) = column.replace(Column::of(place, step, dot)) {
                    done.put_into(&mut run);
                }
            }
        }
    }
    if let Some(column) = column {
        column.put_into(&mut run);
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}

/// A bar, a square or a point: where it is, and the step it is of, or the
/// first of them when several are one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Block {
    pub(super) step: usize,
    pub(super) along: f64,
    pub(super) end: f64,
    pub(super) low: f64,
    pub(super) high: f64,
}

impl Block {
    /// That of the item at `step` of `series`.
    pub(super) fn of(series: &Series, step: usize) -> Block {
        let (low, high) = series.low_high(step);
        let along = series.along(step);
        Block { step, along, end: series.along_end(step).unwrap_or(along), low, high }
    }
}

/// The items of `series` within `extent` for a width of `columns` pixels:
/// each, or one for each column where there are more, from the lowest of
/// them to the highest.
pub(super) fn blocks(series: &Series, extent: &Extent, columns: usize) -> Vec<Block> {
    let steps = seen(series, extent);
    let merge = steps.len() > columns.max(1);
    let wide = columns.max(1) as f64;
    let mut blocks: Vec<Block> = Vec::new();
    let mut last = i64::MIN;
    for step in steps {
        let next = Block::of(series, step);
        if next.high.is_nan() {
            continue;
        }
        let place = (extent.fraction(next.along) * wide).floor() as i64;
        match blocks.last_mut() {
            Some(block) if merge && place == last => {
                block.end = block.end.max(next.end);
                block.low = block.low.min(next.low.min(next.high));
                block.high = block.high.max(next.high.max(next.low));
            }
            _ => blocks.push(next),
        }
        last = place;
    }
    blocks
}

/// How many points fall into each cell of a grid of `columns` by `rows`,
/// row by row from the lowest values, and the most of any.
pub(super) fn density(
    series: &Series,
    along: &Extent,
    up: &Extent,
    (columns, rows): (usize, usize),
) -> (Vec<u32>, u32) {
    let mut cells = vec![0_u32; columns * rows];
    let mut most = 0;
    for step in seen(series, along) {
        let across = along.fraction(series.along(step)) * columns as f64;
        let upward = up.fraction(series.value(step)) * rows as f64;
        // A place that is not a number is in no cell.
        if !(across >= 0.0 && upward >= 0.0) {
            continue;
        }
        let (column, row) = (across as usize, upward as usize);
        // What stands on the far edge is in the last cell.
        let column = if across == columns as f64 { columns - 1 } else { column };
        let row = if upward == rows as f64 { rows - 1 } else { row };
        if column < columns && row < rows {
            let cell = &mut cells[row * columns + column];
            *cell += 1;
            most = most.max(*cell);
        }
    }
    (cells, most)
}
