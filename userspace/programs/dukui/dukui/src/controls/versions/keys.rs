// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the keyboard does: the keys of an editor that is read, Space and Enter
//! on the lines that are picked, and the commands that go from change to
//! change and copy.

use std::ops::Range;

use dukui_platform::{Key, Named};
use dukui_text::edit::Motion;

use super::PastEnd;
use super::does::{Does, Opening};
use super::rows::RowKind;
use super::widget::{Goal, VersionsWidget, moved};
use crate::clipboard::ClipboardData;
use crate::standard::Standard;
use crate::versions::Side;
use crate::widget::{EventCx, Handled, KeyEvent, KeyPhase};
use crate::{CommandState, Text};

impl VersionsWidget {
    /// The commands that the view has, and why one cannot run now.
    pub(super) fn standard_states(&self) -> Vec<(Standard, CommandState)> {
        let when = |runs: bool, why_not: &'static str| {
            if runs {
                CommandState::available()
            } else {
                CommandState::unavailable(Text::message(why_not))
            }
        };
        let selects = !self.cursor.selected().is_empty();
        let changes = !self.kind.versions.changes().is_empty() || self.kind.past_end.is_some();
        let going = when(changes, "dukui-diff-no-changes");
        vec![
            (Standard::Copy, when(selects, "dukui-field-nothing-selected")),
            (Standard::SelectAll, CommandState::available()),
            (Standard::NextChange, going.clone()),
            (Standard::PreviousChange, going),
        ]
    }

    /// Does `standard`, one of [`VersionsWidget::standard_states`].
    pub(super) fn run(&mut self, cx: &mut EventCx<'_>, standard: Standard) -> Handled {
        match standard {
            Standard::Copy => self.copy(cx),
            Standard::SelectAll => {
                self.select_all(cx.now());
                self.offer(cx);
                moved(cx);
            }
            Standard::NextChange => self.next_change(cx, true),
            Standard::PreviousChange => self.next_change(cx, false),
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn next_change(&mut self, cx: &mut EventCx<'_>, below: bool) {
        match self.go_to_change(below, cx.now()) {
            Some(rows) => {
                cx.announce(self.change_in_words(&rows));
                moved(cx);
            }
            None => {
                let end = if below { PastEnd::Next } else { PastEnd::Previous };
                self.does(cx, &Does::GoOn(end));
            }
        }
    }

    /// A change as the reader says it: what became of which lines.
    pub(super) fn change_in_words(&self, rows: &Range<usize>) -> Text {
        let numbered = |message: &'static str, lines: &Range<usize>| {
            let count = lines.len();
            Text::message(message)
                .arg("count", count)
                .arg("first", lines.start + 1)
                .arg("last", lines.end)
        };
        let lines = |side| self.lines_in(rows.clone(), side);
        match (lines(Side::Old), lines(Side::New)) {
            (Some(old), None) => numbered("dukui-diff-change-removed", &old),
            (None, Some(new)) => numbered("dukui-diff-change-added", &new),
            (_, new) => numbered("dukui-diff-change-changed", &new.unwrap_or_default()),
        }
    }

    /// Puts what is selected on the clipboard, without signs and numbers.
    fn copy(&self, cx: &mut EventCx<'_>) {
        let range = self.cursor.selected();
        if range.is_empty() {
            cx.announce(Text::message("dukui-field-nothing-selected"));
            return;
        }
        let text = self.kind.versions.text(self.cursor.side).copied(range);
        cx.copy(ClipboardData::text(text));
        cx.announce(Text::message("dukui-field-copied"));
    }

    /// Offers what is selected for a middle click in another program.
    pub(super) fn offer(&mut self, cx: &mut EventCx<'_>) {
        let range = self.cursor.selected();
        let text = self.kind.versions.text(self.cursor.side);
        let chosen = (!range.is_empty()).then(|| text.copied(range).to_owned());
        if chosen.is_some() || self.offers {
            self.offers = chosen.is_some();
            cx.set_primary_selection(chosen);
        }
    }

    /// A key that went down.
    pub(super) fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let Key::Named(named) = key.key() else { return Handled::No };
        let held = key.modifiers();
        if held.alt || held.logo || self.rows.len() == 0 {
            return Handled::No;
        }
        let first = key.phase() == KeyPhase::Down;
        match named {
            Named::Space if first && !held.control => return self.tick_picked(cx),
            Named::Enter if first && !held.control => return self.press_enter(cx),
            Named::Escape if !self.cursor.selected().is_empty() => self.collapse(),
            Named::Left | Named::Right if self.is_on_bar() => {
                self.choose_control(*named == Named::Right, held.shift, cx.now());
            }
            _ if !self.go(*named, held.control, held.shift, cx) => return Handled::No,
            _ => {}
        }
        if held.shift {
            self.offer(cx);
        }
        moved(cx);
        Handled::Yes
    }

    /// The keys that go somewhere. Returns whether `named` is one.
    fn go(&mut self, named: Named, control: bool, extend: bool, cx: &EventCx<'_>) -> bool {
        let now = cx.now();
        let motion = match named {
            Named::Up | Named::Down => {
                self.go_down(named == Named::Down, extend, now);
                return true;
            }
            Named::PageUp | Named::PageDown => {
                self.go_page(named == Named::PageDown, extend, now);
                return true;
            }
            Named::Home | Named::End if control => {
                self.cursor.across = None;
                self.go_to_end(named == Named::End, extend, now);
                return true;
            }
            Named::Home => Motion::LineStart,
            Named::End => Motion::LineEnd,
            Named::Left if control => Motion::WordLeft,
            Named::Right if control => Motion::WordRight,
            Named::Left => Motion::Left,
            Named::Right => Motion::Right,
            _ => return false,
        };
        self.cursor.across = None;
        self.go_across(motion, extend, now);
        true
    }

    /// Goes to the next of what a heading or a fold offers, and past the last
    /// to the row below.
    fn choose_control(&mut self, right: bool, extend: bool, now: std::time::Duration) {
        let here = self.shown.iter().find(|shown| shown.at == self.cursor.row);
        let count = here.map_or(0, |shown| shown.controls.len());
        let next =
            if right { self.cursor.control + 1 } else { self.cursor.control.wrapping_sub(1) };
        if next < count {
            self.cursor.control = next;
            self.goal = Some(Goal::Cursor);
        } else {
            self.go_down(right, extend, now);
        }
    }

    /// Space: ticks the lines that are picked, or takes their ticks away when
    /// all have one. On a heading or a fold it presses what the keyboard is at.
    fn tick_picked(&mut self, cx: &mut EventCx<'_>) -> Handled {
        if self.is_on_bar() {
            return self.press_control(cx);
        }
        if self.kind.ticks.is_none() {
            return Handled::No;
        }
        let side = self.form.beside.then_some(self.cursor.side);
        let lines = self.changed_in(self.cursor.picked(), side);
        if lines.is_empty() {
            cx.announce(Text::message("dukui-diff-nothing-to-tick"));
            return Handled::Yes;
        }
        let on = !self.has_ticked(&lines);
        self.does(cx, &Does::Tick(lines, on));
        Handled::Yes
    }

    /// Enter: chooses the lines that are picked, or presses what the keyboard
    /// is at.
    fn press_enter(&mut self, cx: &mut EventCx<'_>) -> Handled {
        if self.is_on_bar() {
            return self.press_control(cx);
        }
        let side = self.cursor.side;
        let lines = self.lines_in(self.cursor.picked(), side);
        let (Some(_), Some(lines)) = (&self.kind.on_choose, lines) else { return Handled::No };
        self.does(cx, &Does::Choose(side, lines));
        Handled::Yes
    }

    /// Presses what the keyboard is at on a heading or a fold. One that was
    /// scrolled out of view comes back into it first.
    fn press_control(&mut self, cx: &mut EventCx<'_>) -> Handled {
        let Some(shown) = self.shown.iter().find(|shown| shown.at == self.cursor.row) else {
            self.goal = Some(Goal::Cursor);
            moved(cx);
            return Handled::Yes;
        };
        let does = match shown.controls.get(self.cursor.control) {
            Some(control) => control.does.clone(),
            None => match shown.row.kind {
                RowKind::Fold(gap) => Does::Open(gap, Opening::All),
                _ => return Handled::No,
            },
        };
        self.does(cx, &does);
        Handled::Yes
    }
}
