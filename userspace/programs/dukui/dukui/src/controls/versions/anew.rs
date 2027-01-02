// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The rows made anew, for other versions, folds, notes or lanes, with what
//! the person looks at in its place: the line that is first in view, the one
//! the cursor is in, what is selected and the folds that are open.
//!
//! A line is found again by its number. When the app shows other versions,
//! that is its number on the side whose text is still the same, as the rows of
//! the other side moved with what was changed there.

use std::collections::BTreeMap;
use std::mem;
use std::time::Duration;

use dukui_text::edit::Editing;

use super::cursor::At;
use super::does::Opening;
use super::page::OPENS;
use super::pointer::{Began, Drag};
use super::rows::{Opened, RowKind, Rows, gap};
use super::widget::{Goal, VersionsWidget};
use crate::versions::{Side, VersionLines, Versions};

/// What stays in its place while the rows are made anew.
#[derive(Clone, Copy, Debug)]
enum Mark {
    Line(Side, usize),
    Heading(usize),
}

impl VersionsWidget {
    /// What is in row `row`: a line, on side `by` where the row has one there.
    fn mark_of(&self, row: usize, by: Side) -> Option<Mark> {
        let row = (row < self.rows.len()).then(|| self.rows.row(row))?;
        if let RowKind::Heading(part) = row.kind {
            return Some(Mark::Heading(part));
        }
        let line = |side| row.line(side).map(|line| Mark::Line(side, line));
        line(by).or_else(|| line(by.other()))
    }

    fn row_of(&self, mark: Option<Mark>) -> usize {
        let last = self.rows.len().saturating_sub(1);
        let found = match mark {
            Some(Mark::Heading(part)) => self.rows.heading(part),
            Some(Mark::Line(side, line)) => self.rows.of_line(side, line),
            None => Some(0),
        };
        found.unwrap_or(last)
    }

    /// Makes the rows anew. What is first in view stays there, by its line on
    /// side `first_by`, and the cursor in its line, by that on `cursor_by`.
    pub(super) fn make_rows(&mut self, first_by: Side, cursor_by: Side) {
        let first = self.mark_of(self.first.0, first_by);
        let at = self.mark_of(self.cursor.row, cursor_by);
        let from = self.mark_of(self.cursor.from, cursor_by);
        let (fresh, was_on_bar) = (self.rows.len() == 0, self.is_on_bar());
        let rows = Rows::new(&self.kind.versions, self.form, &self.opened);
        let holds_rows = |drag: &Drag| !matches!(drag.began, Began::Scrolling { .. });
        if rows != self.rows && self.drag.as_ref().is_some_and(holds_rows) {
            // What it went over are other rows now.
            self.drag = None;
        }
        self.rows = rows;
        self.notes.clear();
        for (index, (side, line)) in self.kind.notes.iter().enumerate() {
            let row = self.rows.of_line(*side, *line);
            // A note about a line that the text does not have stands at the end.
            let row = row.or(self.rows.len().checked_sub(1));
            self.notes.entry(row.unwrap_or(0)).or_default().push(index);
        }
        self.heights = self.guess_heights();
        self.shown.clear();
        self.stale = false;
        if fresh {
            self.begin();
            return;
        }
        self.first.0 = self.row_of(first);
        self.cursor.from = self.row_of(from);
        self.cursor.row = self.row_of(at);
        match self.here() {
            Some((_, line)) if was_on_bar => self.put(line, At::Start, false, Duration::ZERO),
            Some(_) => {}
            None => self.collapse(),
        }
    }

    /// Where the person is before they went anywhere: at the first change.
    fn begin(&mut self) {
        if let Some(rows) = self.rows.change_at_end(false) {
            let first = self.first;
            self.go_to_rows(&rows, Duration::ZERO);
            // A view that comes back is where it was.
            if first != (0, 0.0) {
                self.goal = None;
            }
        } else if self.rows.len() > 0 {
            self.go_to(0, At::Start, false, Duration::ZERO);
        }
    }

    /// Shows other versions.
    pub(super) fn take_versions(&mut self, versions: &Versions) {
        let before = mem::replace(&mut self.kind.versions, versions.clone());
        let same = |side: Side| before.text(side) == versions.text(side);
        let by = if same(Side::Old) && !same(Side::New) { Side::Old } else { Side::New };
        let keeps_text = same(self.cursor.side);
        self.opened = still_open(&self.opened, &before, versions, by);
        self.texts.forget();
        self.words.forget();
        self.widest = 0.0;
        self.drag = None;
        self.finds_forgotten();
        if keeps_text {
            self.make_rows(by, self.cursor.side);
            return;
        }
        self.cursor.editing = Editing::default();
        self.make_rows(by, by);
        if self.rows.len() > 0 {
            self.go_to(self.cursor.row, At::Start, false, Duration::ZERO);
            self.goal = None;
        }
    }

    /// Opens a fold. What stands above it stays where it is. A heading, whose
    /// lines come above it, goes down for them as far as the middle of the
    /// view, and then stays: the person looks at its part, and there may be
    /// thousands of lines.
    pub(super) fn open(&mut self, gap: usize, way: Opening, now: Duration) {
        let Some(row) = self.rows.of_gap(gap) else { return };
        let (hidden, on_it) = (self.rows.hidden(row), self.cursor.row == row);
        let shown = self.shown.iter().find(|shown| shown.at == row);
        let top = shown.map_or(0.0, |shown| shown.top - self.view.top());
        let opened = self.opened.entry(gap).or_default();
        match way {
            Opening::Above => opened.top = opened.top.saturating_add(OPENS),
            Opening::Below => opened.bottom = opened.bottom.saturating_add(OPENS),
            Opening::All => opened.top = usize::MAX,
        }
        self.make_rows(Side::New, self.cursor.side);
        let Some(row) = self.rows.heading(gap) else {
            if on_it {
                self.goal = Some(Goal::Cursor);
            }
            return;
        };
        let lines = hidden as f64 * self.texts.line_height();
        let down = (top + lines).min(top.max(self.view.height() / 2.0));
        self.scroll_to(self.heights.top(row) - down);
        if on_it && row > 0 {
            // The line above the heading is the last of those that came.
            self.go_to(row - 1, At::Start, false, now);
            self.goal = None;
        }
    }
}

/// What is open of the gaps of `versions` when `opened` was of those of
/// `before`: the same lines, by their numbers on side `by`.
fn still_open(
    opened: &BTreeMap<usize, Opened>,
    before: &Versions,
    versions: &Versions,
    by: Side,
) -> BTreeMap<usize, Opened> {
    let lines = |versions: &Versions, at: usize| {
        let (old, new) = gap(versions, at);
        if by == Side::Old { old } else { new }
    };
    let mut open = VersionLines::new();
    for (at, opened) in opened {
        let gap = lines(before, *at);
        open.add(by, gap.start..gap.start + opened.top.min(gap.len()));
        open.add(by, gap.end - opened.bottom.min(gap.len())..gap.end);
    }
    if open.is_empty() {
        return BTreeMap::new();
    }
    let around = |line: usize| {
        let ranges = open.ranges(by);
        let range = ranges.get(ranges.partition_point(|range| range.end <= line));
        range.filter(|range| range.start <= line)
    };
    (0..=versions.parts().len())
        .filter_map(|at| {
            let gap = lines(versions, at);
            let last = gap.end.checked_sub(1)?;
            let top = around(gap.start).map_or(0, |range| range.end.min(gap.end) - gap.start);
            let bottom = around(last).map_or(0, |range| gap.end - range.start.max(gap.start));
            let any = !gap.is_empty() && (top, bottom) != (0, 0);
            any.then_some((at, Opened { top, bottom }))
        })
        .collect()
}
