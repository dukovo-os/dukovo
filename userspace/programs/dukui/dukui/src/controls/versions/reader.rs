// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the screen reader is told: a list of what is in view, where a line says
//! its number, what became of it, its words, letters in it that do not show and
//! whether it is ticked, and a heading and a fold offer what they do. The hatching where a side has no
//! line says nothing, and a note is read after its line.

use dukui_render::geometry::{Point, Rect, Size};

use super::does::Does;
use super::page::{Cell, Control, ShownRow, Tone};
use super::rows::RowKind;
use super::widget::{VersionsWidget, moved};
use crate::access::{self, Action, Role, State, TextRun};
use crate::controls::field::{find_bar, hidden_in};
use crate::versions::Side;
use crate::widget::{AccessCx, EventCx, Handled};
use crate::{Text, TickState};

/// The longest name of a line, in bytes: the reader reads on in its text.
const LONGEST_NAME: usize = 1024;

/// What tells the keys of the parts apart: lines, headings, folds, and what
/// the last two offer.
const HEADING: u64 = 1 << 60;
const FOLD: u64 = 2 << 60;
const OFFER: u64 = 4 << 60;

/// The level of a part's heading, which stands in a page of its own headings.
const LEVEL: u8 = 3;

/// The key of a line, which it keeps while the folds around it open.
fn line_key(side: Side, line: usize) -> u64 {
    (line as u64) << 1 | side as u64
}

/// The key of a heading or a fold.
fn row_key(shown: &ShownRow) -> u64 {
    match shown.row.kind {
        RowKind::Heading(part) => HEADING | part as u64,
        RowKind::Fold(gap) => FOLD | gap as u64,
        RowKind::Same | RowKind::Changed(_) => 0,
    }
}

/// The key of the offer `number` of a heading or a fold.
fn offer_key(shown: &ShownRow, number: usize) -> u64 {
    OFFER | row_key(shown) | (number as u64) << 56
}

/// What a part of the view is, by its key.
enum Asked {
    Line(usize, Side, usize),
    Row(usize),
    /// What stands at a place among what a heading or a fold offers.
    Offer(usize, usize, Does),
}

impl VersionsWidget {
    pub(super) fn tell(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::List);
        if let Some(name) = &self.kind.name {
            node.set_name(name.clone());
        }
        node.set_description(
            Text::message("dukui-diff-count")
                .arg("added", self.kind.versions.added())
                .arg("removed", self.kind.versions.removed()),
        );
        find_bar::describe(self, cx, node);
        let corner = cx.bounds().origin;
        for shown in &self.shown {
            if shown.row.has_text() {
                // What is the same on both sides is read once.
                let same = shown.row.kind == RowKind::Same;
                let read = shown.cell(self.cursor.side).filter(|_| same);
                let cells = read.map_or(&shown.cells[..], std::slice::from_ref);
                for cell in cells {
                    let key = line_key(cell.side, cell.line);
                    node.add_part(
                        key,
                        self.place_of(corner, shown, cell),
                        self.line(corner, shown, cell),
                    );
                }
            } else {
                let at = Point::new(corner.x, corner.y + shown.top);
                let place = Rect::new(at, Size::new(self.view.width(), shown.height));
                node.add_part(row_key(shown), place, self.bar_node(corner, shown));
            }
            for note in self.notes.get(&shown.at).into_iter().flatten() {
                node.add_child_here(*note);
            }
        }
    }

    fn place_of(&self, corner: Point, shown: &ShownRow, cell: &Cell) -> Rect {
        let lane = &self.lanes[cell.lane];
        let at = Point::new(corner.x + lane.left, corner.y + shown.top);
        Rect::new(at, Size::new(lane.right - lane.left, shown.height))
    }

    /// The node of a line: "Line 42, removed, …, in the commit".
    fn line(&self, corner: Point, shown: &ShownRow, cell: &Cell) -> access::Node {
        let mut node = access::Node::default();
        node.set_role(Role::ListItem);
        let (message, other) = match (cell.tone, cell.side) {
            (Tone::Same, _) => ("dukui-diff-line", None),
            (Tone::Added, _) => ("dukui-diff-line-added", None),
            (Tone::Removed, _) => ("dukui-diff-line-removed", None),
            (Tone::Moved(other), Side::Old) => ("dukui-diff-line-moved-away", Some(other)),
            (Tone::Moved(other), Side::New) => ("dukui-diff-line-moved-here", Some(other)),
        };
        let mut first = Text::message(message).arg("line", cell.line + 1);
        if let Some(other) = other {
            first = first.arg("other", other + 1);
        }
        let line = self.kind.versions.text(cell.side).line(cell.line);
        let line = &line[..line.floor_char_boundary(LONGEST_NAME)];
        let hidden = hidden_in(line).count();
        let words = if line.trim().is_empty() && hidden == 0 {
            Text::message("dukui-diff-blank")
        } else {
            Text::data(line)
        };
        let mut parts = vec![first, words];
        if hidden > 0 {
            parts.push(Text::message("dukui-diff-hidden").arg("count", hidden));
        }
        parts.extend(cell.end.as_ref().map(|(end, _)| end.clone()));
        if let Some(ticks) = self.kind.ticks.as_ref().filter(|_| cell.tone != Tone::Same) {
            if ticks.lines.contains(cell.side, cell.line) {
                parts.push(ticks.words.clone());
                node.set_state(State::Checked);
            }
            node.add_action(Action::Default);
            if let Some(reason) = self.can_tick.reason.as_ref().filter(|_| !self.can_tick.available)
            {
                node.set_disabled(reason.clone());
            }
        } else if self.kind.on_choose.is_some() {
            node.add_action(Action::Default);
        }
        node.set_parts(parts);
        node.add_action(Action::Focus);
        let here = self.cursor.row == shown.at
            && shown.cell(self.cursor.side).is_some_and(|it| std::ptr::eq(it, cell));
        if self.keyboard_in_text() && here {
            node.set_state(State::Focused);
        }
        let lane = &self.lanes[cell.lane];
        for block in &cell.laid.blocks {
            let left = corner.x + lane.text - self.across + block.at.x;
            let at = Point::new(left, corner.y + shown.top + block.at.y);
            for run in TextRun::lines(block.laid.text(), &block.laid, at) {
                node.add_text_run(run);
            }
        }
        node
    }

    /// The node of a heading or a fold, with what it offers.
    fn bar_node(&self, corner: Point, shown: &ShownRow) -> access::Node {
        let mut node = access::Node::default();
        if matches!(shown.row.kind, RowKind::Heading(_)) {
            node.set_role(Role::Heading);
            node.set_heading_level(LEVEL);
        } else {
            node.set_role(Role::Group);
        }
        if let Some((words, ..)) = &shown.words {
            node.set_name(words.clone());
        }
        node.add_action(Action::Focus);
        let here = self.keyboard_in_text() && self.cursor.row == shown.at;
        if here && shown.controls.is_empty() {
            node.set_state(State::Focused);
        }
        for (number, control) in shown.controls.iter().enumerate() {
            let mut offer = self.offer_node(control);
            if here && self.cursor.control == number {
                offer.set_state(State::Focused);
            }
            let at = Point::new(corner.x + control.place.left(), corner.y + control.place.top());
            node.add_part(offer_key(shown, number), Rect::new(at, control.place.size), offer);
        }
        node
    }

    fn offer_node(&self, control: &Control) -> access::Node {
        let mut node = access::Node::default();
        node.set_name(control.name.clone());
        if let (Does::TickPart(part), Some(ticks)) = (&control.does, &self.kind.ticks) {
            node.set_role(Role::CheckBox);
            let of = self.part(*part).map(|part| ticks.lines.of_part(&self.kind.versions, part));
            match of {
                Some(TickState::On) => node.set_state(State::Checked),
                Some(TickState::Partly) => node.set_state(State::Mixed),
                Some(TickState::Off) | None => {}
            }
            node.set_description(ticks.words.clone());
        } else {
            node.set_role(Role::Button);
        }
        node.add_action(Action::Default);
        node.add_action(Action::Focus);
        if let Some(reason) = control.state.reason.as_ref().filter(|_| !control.state.available) {
            node.set_disabled(reason.clone());
        }
        node
    }

    /// What in view has the key `key`.
    fn asked(&self, key: u64) -> Option<Asked> {
        self.shown.iter().find_map(|shown| {
            if let Some(cell) =
                shown.cells.iter().find(|cell| line_key(cell.side, cell.line) == key)
            {
                return Some(Asked::Line(shown.at, cell.side, cell.line));
            }
            if shown.row.has_text() {
                return None;
            }
            if row_key(shown) == key {
                return Some(Asked::Row(shown.at));
            }
            let mut offers = shown.controls.iter().enumerate();
            let (number, offer) = offers.find(|(number, _)| offer_key(shown, *number) == key)?;
            Some(Asked::Offer(shown.at, number, offer.does.clone()))
        })
    }

    /// What the reader asks of a line, or of what a heading or a fold offers.
    pub(super) fn reader_asks(&mut self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        let Some(asked) = cx.part().and_then(|key| self.asked(key)) else { return Handled::No };
        match (action, asked) {
            (Action::Default, Asked::Offer(.., does)) => self.does(cx, &does),
            (Action::Default, Asked::Line(row, side, line)) => {
                let lines = self.changed_in(row..row + 1, Some(side));
                if self.kind.ticks.is_some() && !lines.is_empty() {
                    let on = !self.has_ticked(&lines);
                    self.does(cx, &Does::Tick(lines, on));
                } else {
                    self.does(cx, &Does::Choose(side, line..line + 1));
                }
            }
            (
                Action::Focus,
                asked @ (Asked::Line(row, ..) | Asked::Row(row) | Asked::Offer(row, ..)),
            ) => {
                if let Asked::Line(_, side, _) = asked {
                    self.cursor.side = side;
                }
                self.go_to(row, super::cursor::At::Start, false, cx.now());
                if let Asked::Offer(_, number, _) = asked {
                    self.cursor.control = number;
                }
                cx.focus_self();
                moved(cx);
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }
}
