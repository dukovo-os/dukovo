// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a screen reader is told of the sides: a heading over each place in view
//! that says where it stands, then the lines of the one side and then those of
//! the other, each with its side, its number, and whether it is in the result.

use dukui_render::geometry::{Point, Rect, Size};

use super::rows::Row;
use super::{Cell, Cursor, ShownRow, SidesWidget, moved};
use crate::Text;
use crate::access::{self, Action, Role, State, TextRun};
use crate::controls::merging::words::place_in_words;
use crate::merging::{Kind, MergeEdit, Side};
use crate::widget::{AccessCx, EventCx, Handled};

/// The longest name of a line, in bytes: the reader reads on in its text.
const LONGEST_NAME: usize = 1024;

/// What tells the key of a heading from a line's.
const HEADING: u64 = 1 << 60;

/// The level of a place's heading, which stands in a page of its own headings.
const LEVEL: u8 = 3;

/// The key of a line.
fn line_key(side: Side, line: usize) -> u64 {
    (line as u64) << 2 | side as u64
}

impl SidesWidget {
    pub(super) fn tell(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::List);
        node.set_name(
            Text::message("dukui-merge-sides")
                .arg("one", self.name(Side::One))
                .arg("other", self.name(Side::Other)),
        );
        let corner = cx.bounds().origin;
        let mut from = 0;
        // The lines of a region are told side by side, and not row by row.
        while let Some(first) = self.shown.get(from) {
            let region = first.row.region();
            let count = self.shown[from..].iter().take_while(|shown| shown.row.region() == region);
            let rows = &self.shown[from..from + count.count()];
            from += rows.len();
            let kind = self.draft().regions()[region].kind;
            if let Some(place) = self.draft().place_at(region) {
                let mut heading = access::Node::default();
                heading.set_role(Role::Heading);
                heading.set_heading_level(LEVEL);
                let count = self.draft().places().count();
                heading.set_name(place_in_words(&place, count));
                heading.add_action(Action::Default);
                let at = self.place_of(corner, first.top, (0.0, self.view.width()));
                node.add_part(HEADING | region as u64, at, heading);
            }
            // What both have is read once.
            let same = matches!(kind, Kind::Same | Kind::Alike);
            let sides: &[Side] =
                if same { &[self.cursor.side] } else { &[Side::Base, Side::One, Side::Other] };
            for side in sides {
                for shown in rows {
                    if let Row::Name { of, .. } = shown.row
                        && of == *side
                    {
                        let mut name = access::Node::default();
                        name.set_role(Role::ListItem);
                        name.set_name(self.row_name(region, of));
                        let at = self.place_of(corner, shown.top, (0.0, self.view.width()));
                        node.add_part(HEADING | (shown.at as u64) << 24 | 1 << 59, at, name);
                    }
                    let own = shown.cells.iter().find(|cell| cell.side == *side);
                    let cell = own.or(shown.cells.first().filter(|_| same));
                    let Some(cell) = cell else { continue };
                    let lane = &self.lanes[cell.lane];
                    let at = self.place_of(corner, shown.top, (lane.left, lane.right));
                    node.add_part(
                        line_key(cell.side, cell.line),
                        at,
                        self.line_node(corner, shown, cell),
                    );
                }
            }
        }
    }

    fn place_of(&self, corner: Point, top: f64, (left, right): (f64, f64)) -> Rect {
        let at = Point::new(corner.x + left, corner.y + top);
        Rect::new(at, Size::new(right - left, self.line_height()))
    }

    /// The node of a line: "moon-phases, line 23, changed: …".
    fn line_node(&self, corner: Point, shown: &ShownRow, cell: &Cell) -> access::Node {
        let mut node = access::Node::default();
        node.set_role(Role::ListItem);
        let region = shown.row.region();
        let kind = self.draft().regions()[region].kind;
        let message = match (kind, cell.changed && cell.side != Side::Base) {
            (Kind::Same, _) => "dukui-merge-line-same",
            (_, true) => "dukui-merge-line-changed",
            (_, false) => "dukui-merge-line",
        };
        let first =
            Text::message(message).arg("side", self.name(cell.side)).arg("line", cell.line + 1);
        let (of, version) = super::version(cell.side);
        let line = self.draft().changed(of).text(version).line(cell.line);
        let words = if line.trim().is_empty() {
            Text::message("dukui-diff-blank")
        } else {
            Text::data(&line[..line.floor_char_boundary(LONGEST_NAME)])
        };
        let mut parts = vec![first, words];
        if matches!(kind, Kind::Place(_)) && cell.side != Side::Base {
            match self.tick_of(region, cell.side, cell.line) {
                Some(None) => {
                    parts.push(Text::message("dukui-merge-line-taken"));
                    node.set_state(State::Checked);
                }
                Some(Some(number)) => {
                    parts.push(Text::message("dukui-merge-line-taken-as").arg("number", number));
                    node.set_state(State::Checked);
                }
                None => {}
            }
            node.add_action(Action::Default);
            if let Some(reason) = self.can.reason.as_ref().filter(|_| !self.can.available) {
                node.set_disabled(reason.clone());
            }
        }
        node.set_parts(parts);
        node.add_action(Action::Focus);
        if self.focused && self.cursor.row == shown.at && self.cursor.side == cell.side {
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

    /// What the reader asks of a line or of a place's heading.
    pub(super) fn reader_asks(&mut self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        let Some(key) = cx.part() else { return Handled::No };
        if key & HEADING != 0 {
            let region = (key & !HEADING) as usize;
            if *action == Action::Default && region < self.draft().regions().len() {
                self.send(cx, MergeEdit::go_to(region));
                return Handled::Yes;
            }
            return Handled::No;
        }
        let asked = self.shown.iter().find_map(|shown| {
            let cell = shown.cells.iter().find(|cell| line_key(cell.side, cell.line) == key)?;
            Some((shown.at, cell.side))
        });
        let Some((row, side)) = asked.filter(|(_, side)| *side != Side::Base) else {
            return Handled::No;
        };
        match action {
            Action::Default => {
                self.tick_rows(cx, side, row..row + 1, None);
            }
            Action::Focus => {
                self.cursor = Cursor { side, row, from: row };
                cx.focus_self();
                moved(cx);
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }
}
