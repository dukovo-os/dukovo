// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the person is: a row, the lines picked with it, and the cursor in the
//! text of one side.
//!
//! Up and Down go by rows, since what is above a line in the view is often not
//! the line above it in its text; within a line the editing core moves. In one
//! column the cursor is in whichever line shows in its row; side by side it
//! stays on its side, and skips the rows where that has no line. Headings and
//! folds are stops of their own, where Left and Right choose among what they
//! offer.
//!
//! With Shift, the rows gone over are picked, and the text of the side the
//! cursor began on is selected along them: that is what is copied.

use std::ops::Range;
use std::time::Duration;

use dukui_render::geometry::Point;
use dukui_text::edit::{Editing, Intent, Motion, Selection};

use super::rows::{Row, RowKind};
use super::widget::{Goal, VersionsWidget};
use crate::versions::Side;

/// Where the person is in the view.
pub(super) struct Cursor {
    pub(super) row: usize,
    /// The row that the picked ones began with.
    pub(super) from: usize,
    /// The side whose text the cursor is in.
    pub(super) side: Side,
    pub(super) editing: Editing,
    /// Which of the things that a heading or a fold offers the keyboard is at.
    pub(super) control: usize,
    /// How far across a run of Up and Down began.
    pub(super) across: Option<f64>,
}

impl Cursor {
    pub(super) fn new() -> Cursor {
        Cursor {
            row: 0,
            from: 0,
            side: Side::New,
            editing: Editing::default(),
            control: 0,
            across: None,
        }
    }

    /// The rows that are picked: the one the cursor is in, at the least.
    pub(super) fn picked(&self) -> Range<usize> {
        self.row.min(self.from)..self.row.max(self.from) + 1
    }

    /// The bytes that are selected of the text of its side.
    pub(super) fn selected(&self) -> Range<usize> {
        self.editing.selections()[0].range()
    }
}

/// Where in a line the cursor comes to.
#[derive(Clone, Copy, Debug)]
pub(super) enum At {
    Start,
    End,
    /// This far across, in the first of the lines it wraps to or the last.
    Across(f64, bool),
}

impl VersionsWidget {
    /// The line that the cursor stands in when it is in `row`.
    pub(super) fn line_of(&self, row: Row) -> Option<(Side, usize)> {
        if !row.has_text() {
            return None;
        }
        if self.form.beside {
            return Some((self.cursor.side, row.line(self.cursor.side)?));
        }
        let side = if row.new.is_some() { Side::New } else { Side::Old };
        Some((side, row.line(side)?))
    }

    /// The line that the cursor is in, and none on a heading or a fold.
    pub(super) fn here(&self) -> Option<(Side, usize)> {
        if self.cursor.row >= self.rows.len() {
            return None;
        }
        let row = self.rows.row(self.cursor.row);
        let side = self.cursor.side;
        // With Shift it may be past the last line of its own side.
        row.has_text().then(|| row.line(side).map(|line| (side, line)))?
    }

    /// Whether the cursor stops at row `row`. With `extend` it stops at lines
    /// of text alone.
    fn is_stop(&self, row: usize, extend: bool) -> bool {
        let row = self.rows.row(row);
        if extend { row.has_text() } else { !row.has_text() || self.line_of(row).is_some() }
    }

    /// The next row that the cursor stops at, below `row` or above it.
    fn stop_from(&self, row: usize, down: bool, extend: bool) -> Option<usize> {
        let is_stop = |at: &usize| self.is_stop(*at, extend);
        if down {
            (row + 1..self.rows.len()).find(is_stop)
        } else {
            (0..row.min(self.rows.len())).rev().find(is_stop)
        }
    }

    /// Brings the cursor to row `row`, and with `extend` picks the rows on the
    /// way.
    pub(super) fn go_to(&mut self, row: usize, at: At, extend: bool, now: Duration) {
        let down = row >= self.cursor.row;
        let to = self.rows.row(row);
        self.cursor.row = row;
        self.cursor.control = 0;
        self.goal = Some(Goal::Cursor);
        if extend {
            self.extend_to(to, at, down, now);
            return;
        }
        self.cursor.from = row;
        match self.line_of(to) {
            Some((side, line)) => {
                self.cursor.side = side;
                self.put(line, at, false, now);
            }
            None => self.collapse(),
        }
    }

    /// Selects on to row `to`. Where the cursor's side has no line in it, the
    /// selection ends with the last one before.
    fn extend_to(&mut self, to: Row, at: At, down: bool, now: Duration) {
        let side = self.cursor.side;
        if let Some(line) = to.line(side) {
            self.put(line, at, true, now);
            return;
        }
        self.select_short_of(down);
    }

    /// Selects up to the last line of the cursor's side in the rows that are
    /// picked, or back to the first when not `down`.
    pub(super) fn select_short_of(&mut self, down: bool) {
        let side = self.cursor.side;
        let Some(lines) = self.lines_in(self.cursor.picked(), side) else { return };
        let text = self.kind.versions.text(side);
        let head = if down { text.range(lines.end - 1).end } else { text.range(lines.start).start };
        let anchor = self.cursor.editing.selections()[0].anchor;
        self.cursor.editing.select(vec![Selection::new(anchor, head)], text);
    }

    /// Puts the cursor into line `line` of its side.
    pub(super) fn put(&mut self, line: usize, at: At, extend: bool, now: Duration) {
        let side = self.cursor.side;
        let versions = &self.kind.versions;
        let text = versions.text(side);
        let head = match at {
            At::Start => text.range(line).start,
            At::End => text.range(line).end,
            At::Across(across, last) => {
                let half = self.texts.line_height() / 2.0;
                let top = self.texts.top(versions, side, line);
                let down = if last {
                    self.texts.line(versions, (side, line), &(0.0..1.0), &(0.0..1.0)).height - half
                } else {
                    half
                };
                let at = Point::new(across, top + down.max(0.0));
                let place = Intent::Place { at, extend };
                let mut layouts = self.texts.of(versions, side);
                self.cursor.editing.act(place, text, &mut layouts, now);
                return;
            }
        };
        let chosen = self.cursor.editing.selections()[0];
        let anchor = if extend { chosen.anchor } else { head };
        self.cursor.editing.select(vec![Selection::new(anchor, head)], text);
    }

    /// Selects nothing, and leaves the cursor where it is.
    pub(super) fn collapse(&mut self) {
        let head = self.cursor.editing.selections()[0].head;
        let text = self.kind.versions.text(self.cursor.side);
        self.cursor.editing.select(vec![Selection::caret(head)], text);
        self.cursor.from = self.cursor.row;
    }

    /// Up or Down.
    pub(super) fn go_down(&mut self, down: bool, extend: bool, now: Duration) {
        let mut across = self.cursor.across.unwrap_or(0.0);
        if let Some((side, line)) = self.here() {
            let versions = &self.kind.versions;
            let caret = self.texts.caret(versions, (side, line), &self.cursor.editing);
            across = self.cursor.across.unwrap_or(caret.left());
            let tall = self.texts.line(versions, (side, line), &(0.0..1.0), &(0.0..1.0)).height;
            let by = self.texts.line_height();
            let next = caret.center().y + if down { by } else { -by };
            if (0.0..tall).contains(&next) {
                // Another of the lines that this one wraps to.
                let at = Point::new(across, self.texts.top(versions, side, line) + next);
                let text = versions.text(side);
                let place = Intent::Place { at, extend };
                let mut layouts = self.texts.of(versions, side);
                self.cursor.editing.act(place, text, &mut layouts, now);
                if !extend {
                    self.cursor.from = self.cursor.row;
                }
                self.cursor.across = Some(across);
                self.goal = Some(Goal::Cursor);
                return;
            }
        }
        if let Some(next) = self.stop_from(self.cursor.row, down, extend) {
            self.go_to(next, At::Across(across, !down), extend, now);
        } else if !extend {
            self.collapse();
        }
        self.cursor.across = Some(across);
    }

    /// Page Up or Page Down: to the stop a view further on, or the nearest one
    /// on the way there, or else the next.
    pub(super) fn go_page(&mut self, down: bool, extend: bool, now: Duration) {
        let line = self.texts.line_height();
        let by = (self.view.height() - line).max(line) * if down { 1.0 } else { -1.0 };
        let here = self.cursor.row;
        let to = self.heights.at((self.heights.top(here) + by).max(0.0));
        let is_stop = |at: &usize| self.is_stop(*at, extend);
        let on_the_way =
            if down { (here + 1..=to).rev().find(is_stop) } else { (to..here).find(is_stop) };
        let across = self.cursor.across.unwrap_or(0.0);
        if let Some(stop) = on_the_way.or_else(|| self.stop_from(here, down, extend)) {
            self.scroll_to(self.scrolled() + by);
            self.go_to(stop, At::Across(across, false), extend, now);
        }
        self.cursor.across = Some(across);
    }

    /// The start of everything or its end.
    pub(super) fn go_to_end(&mut self, last: bool, extend: bool, now: Duration) {
        let stop = if last {
            self.stop_from(self.rows.len(), false, extend)
        } else if self.is_stop(0, extend) {
            Some(0)
        } else {
            self.stop_from(0, true, extend)
        };
        if let Some(stop) = stop {
            self.go_to(stop, if last { At::End } else { At::Start }, extend, now);
        }
    }

    /// Left and Right, by a letter or a word, Home and End: within the line.
    /// Past its edge, the cursor crosses to the other side, or goes to the row
    /// above or below.
    pub(super) fn go_across(&mut self, motion: Motion, extend: bool, now: Duration) {
        let Some((side, line)) = self.here() else { return };
        let right = matches!(motion, Motion::Right | Motion::WordRight | Motion::LineEnd);
        let before = self.cursor.editing.selections()[0];
        let versions = &self.kind.versions;
        let text = versions.text(side);
        self.cursor.editing.set_movement(crate::system::cursor_movement());
        let mut layouts = self.texts.of(versions, side);
        self.cursor.editing.act(Intent::Move { motion, extend }, text, &mut layouts, now);
        let after = self.cursor.editing.selections()[0];
        let stays = after.head == before.head && before.is_empty();
        if text.line_at(after.head) == line && !stays {
            if !extend {
                self.cursor.from = self.cursor.row;
            }
            self.goal = Some(Goal::Cursor);
            return;
        }
        self.cursor.editing.select(vec![before], text);
        if !matches!(motion, Motion::LineStart | Motion::LineEnd) {
            self.cross(right, extend, now);
        }
    }

    /// Goes on past the edge of a line.
    fn cross(&mut self, right: bool, extend: bool, now: Duration) {
        let at = if right { At::Start } else { At::End };
        let row = self.rows.row(self.cursor.row);
        let toward = if right { Side::New } else { Side::Old };
        if self.form.beside
            && !extend
            && self.cursor.side != toward
            && let Some(line) = row.line(toward)
        {
            self.cursor.side = toward;
            self.cursor.from = self.cursor.row;
            self.put(line, at, false, now);
            self.goal = Some(Goal::Cursor);
            return;
        }
        if let Some(next) = self.stop_from(self.cursor.row, right, extend) {
            self.go_to(next, at, extend, now);
        }
    }

    /// Selects all of the cursor's side.
    pub(super) fn select_all(&mut self, now: Duration) {
        let side = self.cursor.side;
        let versions = &self.kind.versions;
        let text = versions.text(side);
        let rows = 0..self.rows.len();
        let Some(lines) = self.lines_in(rows, side) else { return };
        let mut layouts = self.texts.of(versions, side);
        self.cursor.editing.act(Intent::SelectAll, text, &mut layouts, now);
        let row = |line: usize| self.rows.of_line(side, line).unwrap_or(0);
        (self.cursor.from, self.cursor.row) = (row(lines.start), row(lines.end - 1));
    }

    /// Goes to the change below the cursor or to the one above it. Returns its
    /// rows, or none past the last.
    pub(super) fn go_to_change(&mut self, below: bool, now: Duration) -> Option<Range<usize>> {
        let rows = self.rows.change_from(self.cursor.row, below)?;
        self.go_to_rows(&rows, now);
        Some(rows)
    }

    /// Brings the cursor to the first line of `rows`, a change, and all of it
    /// into view.
    pub(super) fn go_to_rows(&mut self, rows: &Range<usize>, now: Duration) {
        // Side by side, a change may have no line on the cursor's side.
        let first = self.rows.row(rows.start);
        if self.form.beside && first.line(self.cursor.side).is_none() {
            self.cursor.side = self.cursor.side.other();
        }
        self.go_to(rows.start, At::Start, false, now);
        self.cursor.across = None;
        self.goal = Some(Goal::Rows(rows.clone()));
    }

    /// Whether the cursor is on a heading or a fold.
    pub(super) fn is_on_bar(&self) -> bool {
        self.cursor.row < self.rows.len()
            && matches!(self.rows.row(self.cursor.row).kind, RowKind::Heading(_) | RowKind::Fold(_))
    }
}
