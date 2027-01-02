// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What of the sides is in view: how far the rows are scrolled, what brings a
//! row or a place into view, and the rows that show, which a layout lays out.

use std::rc::Rc;

use dukui_render::geometry::{Point, Rect, Size};

use super::rows::{Row, Rows};
use super::{Cell, Cursor, EDGE, Goal, HEAD_PAD, SIGN, ShownRow, SidesWidget, Top, index, version};
use crate::TextStyle;
use crate::merging::Side;
use crate::versions::Side as Version;
use crate::widget::{Constraints, LayoutCx};
use crate::window_tree::env::Direction;

impl SidesWidget {
    /// How far down the rows scroll.
    pub(super) fn limit(&self) -> f64 {
        (self.rows.len() as f64 * self.line_height() - self.view.height()).max(0.0)
    }

    /// How much of a line's text shows across.
    pub(super) fn text_room(&self) -> f64 {
        let widths = self.lanes.iter().map(|lane| lane.right - lane.text);
        widths.fold(f64::INFINITY, f64::min).clamp(0.0, 1e9)
    }

    /// Scrolls so that the view begins at `y` of the rows. Returns whether that
    /// moves it.
    pub(super) fn scroll_to(&mut self, y: f64) -> bool {
        let before = self.scroll;
        self.scroll = y.clamp(0.0, self.limit());
        self.scroll != before
    }

    pub(super) fn slide_to(&mut self, across: f64) -> bool {
        let before = self.across;
        self.across = across.clamp(0.0, (self.widest - self.text_room()).max(0.0));
        self.across != before
    }

    /// The first line in view, for the result to show it first too.
    pub(super) fn top(&self) -> Option<Top> {
        let rows = self.scroll / self.line_height();
        let at = (rows.floor() as usize).min(self.rows.len().checked_sub(1)?);
        let region = self.row(at).region();
        let own = self.rows.of_region(region).start;
        Some(Top { region, lines: rows - own as f64 })
    }

    /// Puts the keyboard at the first line of a region that one of the sides
    /// has there.
    pub(super) fn begin_at(&mut self, region: usize) {
        let rows = self.rows.of_region(region);
        let sides = [self.cursor.side, Side::One, Side::Other];
        let first = sides.into_iter().find_map(|side| {
            rows.clone().find(|at| self.row(*at).line(side).is_some()).map(|at| (side, at))
        });
        let (side, row) = first.unwrap_or((self.cursor.side, rows.start));
        let row = row.min(self.rows.len().saturating_sub(1));
        self.cursor = Cursor { side, row, from: row };
    }

    /// Makes the rows anew. The line that is first in view stays there, and the
    /// keyboard in its line.
    pub(super) fn make_rows(&mut self, beside: bool) {
        let first = (self.rows.len() > 0).then(|| self.top()).flatten();
        let side = self.cursor.side;
        let keep = |widget: &SidesWidget, at: usize| {
            (at < widget.rows.len()).then(|| (widget.row(at).line(side), widget.row(at).region()))
        };
        let (at, from) = (keep(self, self.cursor.row), keep(self, self.cursor.from));
        self.rows = Rows::new(&self.kind.draft, beside);
        self.stale = false;
        let back = |kept: Option<(Option<usize>, usize)>| {
            let (line, region) = kept?;
            let line = line.and_then(|line| self.rows.of_line(&self.kind.draft, side, line));
            Some(line.unwrap_or(self.rows.of_region(region).start))
        };
        let last = self.rows.len().saturating_sub(1);
        if let (Some(row), Some(from)) = (back(at), back(from)) {
            self.cursor = Cursor { side, row: row.min(last), from: from.min(last) };
        } else if let Some(region) = self.draft().at() {
            self.begin_at(region);
        }
        if let Some(first) = first {
            let rows = self.rows.of_region(first.region);
            let into = first.lines.min(rows.len() as f64);
            self.scroll = (rows.start as f64 + into) * self.line_height();
        }
    }

    /// Scrolls to what is to come into view, no farther than it takes.
    pub(super) fn go_to_goal(&mut self, goal: Goal) {
        let (rows, around) = match goal {
            Goal::Row(row) => (row..row + 1, 1.0),
            Goal::Region(region) => (self.rows.of_region(region), 2.0),
            Goal::Top(top) => {
                let rows = self.rows.of_region(top.region);
                let into = top.lines.clamp(0.0, rows.len() as f64);
                self.scroll_to((rows.start as f64 + into) * self.line_height());
                return;
            }
        };
        let line = self.line_height();
        let tall = self.view.height();
        let around = (around * line).min(tall / 4.0);
        let (top, bottom) = (rows.start as f64 * line, rows.end as f64 * line);
        if top - around < self.scroll || bottom - top + 2.0 * around > tall {
            self.scroll_to(top - around);
        } else if bottom + around > self.scroll + tall {
            self.scroll_to(bottom + around - tall);
        }
    }

    /// Lays out the rows in view.
    pub(super) fn fill(&mut self, cx: &LayoutCx<'_>) {
        self.shown.clear();
        let line = self.line_height();
        let first = (self.scroll / line).floor() as usize;
        let mut top = self.view.top() + first as f64 * line - self.scroll;
        for at in first..self.rows.len() {
            if top >= self.view.bottom() {
                break;
            }
            let row = self.row(at);
            let cells = match row {
                Row::Name { .. } => Vec::new(),
                Row::Before { line, .. } => vec![self.cell(0, Side::Base, line)],
                Row::Lines { one, other, .. } => {
                    let last = self.lanes.len() - 1;
                    let one = one.map(|line| self.cell(0, Side::One, line));
                    let other = other.map(|line| self.cell(last, Side::Other, line));
                    one.into_iter().chain(other).collect()
                }
            };
            let words = match row {
                Row::Name { region, of } => {
                    let words = cx.words(&self.row_name(region, of));
                    Some(cx.line(&words, &TextStyle::caption(), None))
                }
                _ => None,
            };
            self.shown.push(ShownRow { at, row, top, cells, words });
            top += line;
        }
    }

    pub(super) fn cell(&mut self, lane: usize, side: Side, line: usize) -> Cell {
        let (of, text) = version(side);
        let versions = self.kind.draft.changed(of);
        let across = self.across..self.across + self.text_room();
        let laid =
            self.texts[index(of)].line(versions, (text, line), &(0.0..f64::INFINITY), &across);
        let changes = versions.changes();
        let after = match text {
            Version::Old => changes.partition_point(|change| change.old.end <= line),
            Version::New => changes.partition_point(|change| change.new.end <= line),
        };
        let change = changes.get(after).filter(|change| match text {
            Version::Old => change.old.start <= line,
            Version::New => change.new.start <= line,
        });
        // The text from before is the same for both sides, so nothing in it is
        // marked for one.
        let words = match change {
            Some(_) if side != Side::Base => {
                self.words[index(of)].of(versions, after, (text, line))
            }
            _ => Rc::default(),
        };
        Cell { lane, side, line, changed: change.is_some(), words, laid }
    }

    /// Places the heads over their lanes, and each over a half of the one lane
    /// where there is no room for two. Returns where they end.
    pub(super) fn place_heads(&mut self, cx: &mut LayoutCx<'_>, (width, whole): (f64, f64)) -> f64 {
        let middle = (width / 2.0).floor();
        let across = match &self.lanes[..] {
            [one, other] => [(one.left, one.right), (other.left, other.right)],
            _ => [(0.0, middle), (middle + 1.0, width)],
        };
        let inset = HEAD_PAD + SIGN + HEAD_PAD;
        let mut end = 0.0_f64;
        for (at, (left, right)) in across.into_iter().enumerate().take(cx.len()) {
            let room = Size::new((right - left - inset - HEAD_PAD).max(1.0), f64::INFINITY);
            let size = cx.measure(at, Constraints::loose(room));
            // The lanes stand from left to right in every language, and the
            // words of a head from where its language begins.
            let start = match cx.direction() {
                Direction::LeftToRight => left,
                Direction::RightToLeft => whole - right,
            };
            cx.place(at, Point::new(start + inset, EDGE + HEAD_PAD), size);
            end = end.max(EDGE + size.height + 2.0 * HEAD_PAD);
        }
        let end = end.ceil();
        self.heads = across
            .map(|(left, right)| Rect::new(Point::new(left, 0.0), Size::new(right - left, end)));
        end
    }
}
