// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A grid whose items fill a column down and go on in the one beside it,
//! as the List view of a file manager lays out names. It scrolls sideways,
//! so that every column is as tall as the view.
//!
//! To the list each column is a row, which it lays out, scrolls and finds
//! in its own space, turned on its side (`../space.rs`). What differs is
//! how the grid is split: the columns' width comes from the view, and how
//! many items one holds from how tall the tallest of their cells is, which
//! only measuring tells. A layout therefore measures the cells it has, and
//! when they call for more or fewer to a column it splits the items again
//! and has the host describe the columns anew, in the same frame. When the
//! columns jump as the list scrolls, look at [`Sideways::tall`]: it only
//! grows until the app describes the items anew.

use crate::layout::{Size, TRACK, Vector};
use crate::widget::{Constraints, EventCx, Handled, LayoutCx, ScrollDelta, notch};
use crate::window_tree::env::Direction;

use super::super::entries::Entry;
use super::super::widget::{FIRST_ESTIMATE, FIRST_SCREEN, ListWidget, SLACK};
use super::{Across, Grid};

/// How wide a column is taken to be before the first layout.
const FIRST_COLUMN: f64 = 200.0;

/// How a list lays its rows side by side, if it does.
#[derive(Default)]
pub(in super::super) struct Sideways {
    /// Whether it does.
    pub(in super::super) on: bool,
    /// The room after each column, which is part of its length.
    pub(in super::super) after: f64,
    /// How tall a cell is: the tallest of those measured since the app
    /// last described the items.
    tall: Option<f64>,
    /// Whether the app described the items since the cells were measured,
    /// so that they may be lower now.
    anew: bool,
}

impl ListWidget {
    /// Lays the list out down or sideways, as its source and its items now
    /// ask. What it knew of the rows' heights is of no use the other way.
    pub(in super::super) fn turn(&mut self) {
        let on = match (self.source.grid(), &self.snapshot) {
            (Some(grid), Some(snapshot)) => grid.sideways(snapshot),
            _ => false,
        };
        if on == self.sideways.on {
            return;
        }
        self.sideways = Sideways { on, ..Sideways::default() };
        self.viewport = Size::new(self.viewport.height, self.viewport.width);
        self.coasting.unmoved();
        self.forget_heights(if on { FIRST_COLUMN } else { FIRST_ESTIMATE });
    }

    /// Notes that the app described the items anew.
    pub(in super::super) fn cells_described(&mut self) {
        self.sideways.anew = true;
    }

    /// Lays out a list whose rows are columns side by side, in `room`.
    /// Returns the widget's size.
    pub(in super::super) fn lay_columns(
        &mut self,
        cx: &mut LayoutCx<'_>,
        room: Constraints,
        width: f64,
    ) -> Size {
        let Some(shape) = self.source.grid().map(Grid::shape) else { return room.min };
        let columns = shape.across((width - 2.0 * self.inset).max(0.0), cx.inherited.tokens);
        self.widen_columns(columns);
        let height = if room.max.height.is_finite() { room.max.height } else { FIRST_SCREEN };
        let gap = shape.gap.px(cx.inherited.tokens);
        let cell = self.measure_cells(cx, columns.width, gap);
        self.split_down(Size::new(width, height), cell, gap);
        self.take_jump();
        self.limit = (self.content_length() - width).max(0.0);
        self.offset = self.offset.clamp(0.0, self.limit);
        // As tall as the items need where nothing says how tall to be.
        let height = if room.max.height.is_finite() {
            height
        } else {
            let held = self.across.count.min(self.snapshot_items());
            let cells = self.across.step * held as f64 - gap;
            (cells + self.track + 2.0 * self.inset).max(room.min.height)
        };
        self.viewport = Size::new(height, width);
        Size::new(width, height)
    }

    /// Has every column be as wide as `columns` says, which none has to be
    /// measured for, with the one at the start of the view kept there.
    fn widen_columns(&mut self, columns: Across) {
        let top = self.top_entry();
        self.sideways.after = columns.step - columns.width;
        self.measured = true;
        if self.entries.estimate() == columns.step && self.entries.uniform() {
            return;
        }
        self.entries.set_estimates(columns.step, None);
        if let Some((entry, within)) = top
            && let Some(at) = self.entries.index_of(entry)
        {
            self.offset = self.entries.top(at) + within.min(columns.step);
        }
    }

    /// Measures the cells described, `width` wide and `gap` apart, and has
    /// every column lay them out alike. Returns how tall each is.
    fn measure_cells(&mut self, cx: &mut LayoutCx<'_>, width: f64, gap: f64) -> f64 {
        // A field may be taller than the name it is in place of, and
        // renaming moves nothing.
        let renamed = self.renamed_at().map(|(entry, _)| entry);
        let columns: Vec<(usize, usize)> = (0..self.shown.len().min(cx.len()))
            .filter_map(|child| match self.shown[child] {
                Entry::Item(row) => Some((child, self.held_by(row))),
                Entry::Header(_) => None,
            })
            .filter(|(_, held)| *held > 0)
            .collect();
        let mut measure = |child: usize, held: usize, cell: f64| {
            let least = if cell > 0.0 { held as f64 * (cell + gap) } else { 0.0 };
            let room =
                Constraints { min: Size::new(width, least), max: Size::new(width, f64::INFINITY) };
            cx.measure(child, room).height / held as f64 - gap
        };
        let anew = std::mem::take(&mut self.sideways.anew) && !columns.is_empty();
        let known = self.sideways.tall.filter(|_| !anew).unwrap_or(0.0);
        let measured: Vec<f64> =
            columns.iter().map(|(child, held)| measure(*child, *held, known)).collect();
        let tallest = |renames: bool| {
            let counted = columns
                .iter()
                .zip(&measured)
                .filter(|((child, _), _)| (Some(self.shown[*child]) == renamed) == renames);
            counted.map(|(_, cell)| *cell).reduce(f64::max)
        };
        let cell = match tallest(false).or_else(|| tallest(true)) {
            Some(cell) => cell.max(known),
            None => self.sideways.tall.unwrap_or(FIRST_ESTIMATE),
        };
        for ((child, held), found) in columns.iter().zip(&measured) {
            if (found - cell).abs() > SLACK {
                measure(*child, *held, cell);
            }
        }
        self.sideways.tall = Some(cell);
        cell
    }

    /// How many items the column `row` holds.
    pub(in super::super) fn held_by(&self, row: usize) -> usize {
        match (self.source.grid(), &self.snapshot) {
            (Some(grid), Some(snapshot)) => grid.held(snapshot, row),
            _ => 0,
        }
    }

    fn snapshot_items(&self) -> usize {
        self.snapshot.as_ref().map_or(0, |snapshot| self.source.items(snapshot))
    }

    /// Moves the columns as the fingers say, or a whole column for each notch
    /// of a wheel, so that it leaves none cut in two. A wheel that only turns
    /// down moves them on. The scroll has no layer, and so no coast.
    pub(in super::super) fn scrolled_sideways(
        &mut self,
        cx: &mut EventCx<'_>,
        scroll: &ScrollDelta,
    ) -> Handled {
        let Vector { x, y } = scroll.delta();
        let across = if cx.direction() == Direction::RightToLeft { -x } else { x };
        let by = if x == 0.0 { y } else { across };
        let by = if scroll.precise() { by } else { by / notch() * self.entries.estimate() };
        let wanted = (self.offset + by).clamp(0.0, self.limit);
        if wanted == self.offset {
            // At its end, the wheel goes to the scroll around the list.
            return Handled::No;
        }
        self.offset = wanted;
        cx.relayout();
        Handled::Yes
    }

    /// Splits the items into columns of as many cells, `cell` tall and
    /// `gap` apart, as fit in a widget of `size`, over a mouse's scroll
    /// bar where the columns do not all show.
    fn split_down(&mut self, size: Size, cell: f64, gap: f64) {
        let tall = size.height - 2.0 * self.inset;
        let whole = Across::stacked(cell, gap, tall);
        let columns = self.snapshot_items().div_ceil(whole.count);
        let length = self.entries.estimate() * columns as f64 - self.sideways.after;
        let scrolls = length + 2.0 * self.inset > size.width + SLACK;
        self.track = if scrolls && !self.touchpad { TRACK } else { 0.0 };
        self.across = Across::stacked(cell, gap, tall - self.track);
        self.split_rows();
    }
}
