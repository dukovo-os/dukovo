// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Which rows a list has described: what is in view in the frame that
//! shows it, and the screen before and after it a part with each frame.
//!
//! The rows beside the view are there for a scroll to find, which the
//! render thread may run ahead of the app. But to describe a screen of
//! small icons takes most of a frame, and two more with it would make the
//! first look of a folder, or a jump to its end, late by several. So each
//! frame takes in a [`STEP`] beside what is described, on the side that has
//! less, until both have a screen; a scroll that moves less than that with
//! each frame never comes to a row that is not there. Where that is but a
//! [`FEW`] items, as in most lists, they come in one frame, with what is in
//! view: a frame of a few more costs less than another one.
//!
//! A scroll takes the next step once some of a screen beside it is missing,
//! and not with each row: a frame with other rows lays the list out, and one
//! with the same rows only moves them. It is no later than the render thread
//! asks for rows ([`MISSING`]), which would ask in vain at each frame.
//!
//! A scroll takes the next step when a whole one is due, and not with each
//! row: a frame with other rows is laid out and drawn as a whole, and one
//! with the same rows only moves them.
//!
//! A scroll that shows blanks for a frame has outrun the steps. Rows that
//! are described anew at each frame, while nothing moves, are ones whose
//! place among those wanted changes from fill to fill: see
//! [`ListWidget::beside`].

use std::collections::HashSet;
use std::ops::Range;

use dukui_render::compose::MISSING;

use super::entries::Entry;
use super::widget::{EntryKey, ListWidget};

/// How much of a screen one frame takes in beside what is described.
const STEP: f64 = 0.25;

/// How many items a frame describes at the least, where so many are left: a
/// screen of a list and the one before and after it. That takes a small part
/// of a frame.
const FEW: usize = 100;

/// How many rows a list describes to learn how tall they are, before its
/// first layout: more than most short lists have, whose first fill is their
/// last.
const FIRST_ROWS: usize = 16;

/// How many rows of a grid, each a row of cells.
const FIRST_GRID_ROWS: usize = 2;

/// What of a list is described, and what it waits for.
#[derive(Default)]
pub(super) struct Described {
    /// Whether what is in view has a row that no child shows, as the last
    /// layout found.
    lacks: bool,
    /// Whether a step beside the view is due.
    behind: bool,
    /// Whether the next fill takes in a step beside what is described.
    steps: bool,
    /// The keys of the rows shown, from when other items are read to when
    /// the list shows them: the positions in `shown` are of those before.
    keys: Option<HashSet<EntryKey>>,
}

impl Described {
    /// The rows described are the ones shown.
    pub(super) fn shown(&mut self) {
        self.keys = None;
        self.steps = false;
    }

    /// Nothing is in view that could be described.
    pub(super) fn nothing(&mut self) {
        *self = Described::default();
    }
}

impl ListWidget {
    /// The entries the next fill describes: those [`ListWidget::beside`]
    /// says, the header of the section at the top, and the keyboard's row
    /// with its section's header, in order.
    pub(crate) fn wanted(&self) -> Vec<Entry> {
        if self.index.zoom.out {
            return self.zoomed_wanted();
        }
        if self.entries.len() == 0 {
            return Vec::new();
        }
        let window = self.beside();
        let top = self.entries.at(self.offset.max(0.0));
        let section_of = |at: usize| match self.entries.entry(at) {
            Entry::Item(item) => self.entries.section_of(item),
            Entry::Header(_) => None,
        };
        // The header of the section at the first row is described too, so
        // the reader has the name of the group that row is in, and so is
        // the keyboard's row's, which may be far from the rest.
        let cursor = self.keyboard_entry().and_then(|entry| self.entries.index_of(entry));
        let extra = [section_of(top), section_of(window.start), cursor.and_then(section_of)]
            .into_iter()
            .flatten()
            .map(Entry::Header)
            .chain(self.keyboard_entry())
            .filter_map(|entry| self.entries.index_of(entry));
        // The row being renamed keeps its place among the rows described,
        // wherever the reader's cursor goes, so its field and draft stay.
        let renamed = self.renamed_at().and_then(|(entry, _)| self.entries.index_of(entry));
        let mut wanted: Vec<usize> = window.collect();
        for at in extra.chain(renamed) {
            if let Err(place) = wanted.binary_search(&at) {
                wanted.insert(place, at);
            }
        }
        wanted.into_iter().map(|at| self.entries.entry(at)).collect()
    }

    /// The entries in view, with those next to them that are described
    /// within a screen of it, and a step more where the fill takes one.
    fn beside(&self) -> Range<usize> {
        let (view, most) = self.reach();
        let Some(view) = view else { return most };
        let has = self.described_at();
        let mut window = described_around(&view, &most, &has);
        let come = |entries: Range<usize>| -> usize {
            entries.filter(|at| !has(*at)).map(|at| self.items_of(at)).sum()
        };
        let mut comes = come(view.clone());
        if comes == 0 {
            if !self.described.steps {
                return window;
            }
            self.step_beside(&mut window, &view, &most, STEP * self.viewport.height);
            comes = come(window.clone());
        }
        while comes < FEW && window != most {
            let was = window.clone();
            self.step_beside(&mut window, &view, &most, 0.0);
            comes += come(window.start..was.start) + come(was.end..window.end);
        }
        window
    }

    /// How many items the entry at a position shows: those of a grid's row.
    fn items_of(&self, at: usize) -> usize {
        match (self.entries.entry(at), self.source.grid(), &self.snapshot) {
            (Entry::Item(row), Some(grid), Some(snapshot)) => grid.held(snapshot, row),
            _ => 1,
        }
    }

    /// Whether so much beside the view is not described that a step is due:
    /// what a scroll may miss, or what is left before the first entry or
    /// after the last.
    fn is_step_due(&self, has: impl Fn(usize) -> bool) -> bool {
        let (view, most) = self.reach();
        let Some(view) = view else { return !most.clone().all(has) };
        let window = described_around(&view, &most, has);
        let missing = self.viewport.height / f64::from(MISSING);
        let lacks = |from: usize, to: usize| self.entries.top(to) - self.entries.top(from);
        let before = lacks(most.start, window.start);
        let after = lacks(window.end, most.end);
        before >= missing
            || after >= missing
            || before > 0.0 && most.start == 0
            || after > 0.0 && most.end == self.entries.len()
    }

    /// The entries in view, once a layout has found how tall the view and a
    /// row are, and all those that are to be described in the end: until
    /// then, what tells how tall a row is.
    fn reach(&self) -> (Option<Range<usize>>, Range<usize>) {
        let count = self.entries.len();
        let from = self.entries.at(self.offset.max(0.0));
        if self.viewport.height <= 0.0 || !self.measured {
            let rows = if self.source.grid().is_some() { FIRST_GRID_ROWS } else { FIRST_ROWS };
            return (None, from..(from + rows).min(count));
        }
        let screen = self.viewport.height;
        let until = |y: f64| (self.entries.at(y) + 1).min(count);
        let first = self.entries.at((self.offset - screen).max(0.0));
        (Some(from..until(self.offset + screen)), first..until(self.offset + 2.0 * screen))
    }

    /// Takes entries of `step` pixels together into `window`, and one at the
    /// least, on the side of `view` that has less described and is not at
    /// the end of `most`.
    fn step_beside(
        &self,
        window: &mut Range<usize>,
        view: &Range<usize>,
        most: &Range<usize>,
        step: f64,
    ) {
        let top = |at: usize| self.entries.top(at);
        let before = (window.start > most.start).then(|| top(view.start) - top(window.start));
        let after = (window.end < most.end).then(|| top(window.end) - top(view.end));
        match (before, after) {
            (Some(before), after) if after.is_none_or(|after| before < after) => {
                let from = self.entries.at((top(window.start) - step).max(0.0));
                window.start = from.min(window.start - 1).max(most.start);
            }
            (_, Some(_)) => {
                let until = self.entries.at(top(window.end) + step);
                window.end = until.max(window.end + 1).min(most.end);
            }
            _ => {}
        }
    }

    /// Tells whether the entry at a position is described.
    fn described_at(&self) -> impl Fn(usize) -> bool {
        let keys = self.described.keys.as_ref();
        let mut have: Vec<usize> = match keys {
            Some(_) => Vec::new(),
            None => self.shown.iter().filter_map(|entry| self.entries.index_of(*entry)).collect(),
        };
        have.sort_unstable();
        move |at| match keys {
            Some(keys) => {
                self.entry_key(self.entries.entry(at)).is_some_and(|key| keys.contains(&key))
            }
            None => have.binary_search(&at).is_ok(),
        }
    }

    /// Keeps which rows are described, as other items are to be read.
    pub(super) fn keep_described(&mut self) {
        if self.described.keys.is_none() {
            let keys = self.shown.iter().filter_map(|entry| self.entry_key(*entry)).collect();
            self.described.keys = Some(keys);
        }
    }

    /// No row the list shows is one that it shows next.
    pub(super) fn describe_all_anew(&mut self) {
        self.shown.clear();
        self.described.keys = None;
        self.redescribe = true;
    }

    /// Notes what the layout wants that no child shows.
    pub(super) fn note_described(&mut self) {
        let (lacks, behind) = {
            let has = self.described_at();
            let wanted = self.wanted();
            let mut places = wanted.iter().filter_map(|entry| self.entries.index_of(*entry));
            let lacks = places.any(|at| !has(at));
            (lacks, !self.index.zoom.out && self.is_step_due(has))
        };
        self.described.lacks = lacks;
        self.described.behind = behind;
    }

    /// Whether the next fill is to describe other rows, or to tell the
    /// reader of them anew.
    pub(crate) fn asks(&self) -> bool {
        let described = &self.described;
        described.lacks
            || described.steps
            || self.restate
            || self.reread
            || self.redescribe
            || self.ticks_asked()
    }

    /// Whether rows beside the view are to be described in the next frames.
    pub(crate) fn is_behind(&self) -> bool {
        self.described.behind
    }

    /// Has this frame take in a step beside the view, if any is left to
    /// describe.
    pub(crate) fn take_step(&mut self) {
        self.described.steps = self.described.behind && !self.described.lacks;
    }
}

/// The entries next to each other around `view`, and within `most`, that
/// `has` says are described, with all of `view`.
fn described_around(
    view: &Range<usize>,
    most: &Range<usize>,
    has: impl Fn(usize) -> bool,
) -> Range<usize> {
    let start = (most.start..view.start).rev().take_while(|at| has(*at)).last();
    let end = (view.end..most.end).take_while(|at| has(*at)).last();
    start.unwrap_or(view.start)..end.map_or(view.end, |at| at + 1)
}
