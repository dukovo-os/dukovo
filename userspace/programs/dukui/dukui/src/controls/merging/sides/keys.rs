// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard in the sides: the arrows go from line to line and from side to
//! side, with Shift they pick several, Space ticks what is picked, and Enter
//! goes to the place of the line.

use dukui_platform::{Key, Named};

use super::rows::Row;
use super::{Cursor, Goal, SidesWidget, moved, version};
use crate::Text;
use crate::clipboard::ClipboardData;
use crate::merging::Side;
use crate::widget::{EventCx, Handled, KeyEvent, KeyPhase};

impl SidesWidget {
    pub(super) fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let Key::Named(named) = key.key() else { return Handled::No };
        let held = key.modifiers();
        if held.alt || held.logo || self.rows.len() == 0 {
            return Handled::No;
        }
        let first = key.phase() == KeyPhase::Down;
        let row = self.cursor.row;
        let page = ((self.view.height() / self.line_height()).floor() as usize).max(2) - 1;
        let to = match named {
            Named::Space if first && !held.control => {
                self.tick_picked(cx);
                return Handled::Yes;
            }
            Named::Enter if first && !held.control => {
                self.go_here(cx);
                return Handled::Yes;
            }
            Named::Escape if self.cursor.picked().len() > 1 => {
                self.cursor.from = row;
                moved(cx);
                return Handled::Yes;
            }
            Named::Left | Named::Right if !held.control => {
                self.go_across(*named == Named::Right);
                moved(cx);
                return Handled::Yes;
            }
            Named::Up if !held.control => self.beyond(row, false, 1),
            Named::Down if !held.control => self.beyond(row, true, 1),
            Named::PageUp => self.beyond(row, false, page),
            Named::PageDown => self.beyond(row, true, page),
            Named::Home => self.nearest(0, true),
            Named::End => self.nearest(self.rows.len() - 1, false),
            _ => return Handled::No,
        };
        self.go_to_row(to, held.shift);
        self.lead_after_keys();
        moved(cx);
        Handled::Yes
    }

    fn go_to_row(&mut self, row: usize, extend: bool) {
        // In one lane the row says whose line it is.
        if self.lanes.len() == 1
            && let Row::Lines { one, .. } = self.row(row)
        {
            let side = if one.is_some() { Side::One } else { Side::Other };
            if extend && side != self.cursor.side {
                return;
            }
            self.cursor.side = side;
        }
        self.cursor.row = row;
        if !extend {
            self.cursor.from = row;
        }
        self.goal = Some(Goal::Row(row));
    }

    /// Whether row `at` has a line that the keyboard can be at.
    fn has_line(&self, at: usize) -> bool {
        let row = self.row(at);
        if self.lanes.len() == 1 {
            return matches!(row, Row::Lines { .. });
        }
        row.line(self.cursor.side).is_some()
    }

    /// The row with a line nearest to `at`, looked for `down` first.
    fn nearest(&self, at: usize, down: bool) -> usize {
        let below = (at..self.rows.len()).find(|at| self.has_line(*at));
        let above = (0..=at).rev().find(|at| self.has_line(*at));
        let (first, second) = if down { (below, above) } else { (above, below) };
        first.or(second).unwrap_or(at)
    }

    /// The row `by` lines below `row` or above it, past rows without a line.
    fn beyond(&self, row: usize, down: bool, by: usize) -> usize {
        let to = if down { (row + by).min(self.rows.len() - 1) } else { row.saturating_sub(by) };
        let found = self.nearest(to, down);
        // At the last line that there is the keyboard stays where it is.
        if down == (found > row) && found != row { found } else { row }
    }

    /// Goes to the other side, at the same height.
    fn go_across(&mut self, right: bool) {
        let side = if right { Side::Other } else { Side::One };
        if side == self.cursor.side {
            return;
        }
        if self.lanes.len() > 1 {
            self.cursor.side = side;
            let row = self.nearest(self.cursor.row, false);
            self.cursor = Cursor { side, row, from: row };
        } else {
            // In one lane the other side's lines of the place are below or above.
            let rows = self.rows.of_region(self.row(self.cursor.row).region());
            let found = rows.clone().find(|at| self.row(*at).line(side).is_some());
            let Some(row) = found else { return };
            self.cursor = Cursor { side, row, from: row };
        }
        self.goal = Some(Goal::Row(self.cursor.row));
    }

    /// Ticks the lines that are picked, or says that there is nothing to tick.
    fn tick_picked(&mut self, cx: &mut EventCx<'_>) {
        let (side, picked) = (self.cursor.side, self.cursor.picked());
        let own = self.rows.of_region(self.row(self.cursor.row).region());
        let rows = picked.start.max(own.start)..picked.end.min(own.end);
        if !self.tick_rows(cx, side, rows, None) {
            cx.announce(Text::message("dukui-merge-nothing-to-tick"));
        }
    }

    /// The result comes along once the keyboard leaves what is in view.
    fn lead_after_keys(&mut self) {
        if let Some(goal) = self.goal {
            let before = self.scroll;
            self.go_to_goal(goal);
            if self.scroll != before {
                self.lead();
            }
        }
    }

    /// Puts the lines that are picked on the clipboard.
    pub(super) fn copy(&self, cx: &mut EventCx<'_>) {
        let side = self.cursor.side;
        let (of, version) = version(side);
        let versions = self.draft().changed(of).text(version);
        let lines = self.cursor.picked().filter_map(|at| self.row(at).line(side));
        let text: String = lines.map(|line| versions.with_break(line)).collect();
        cx.copy(ClipboardData::text(&text));
        cx.announce(Text::message("dukui-field-copied"));
    }
}
