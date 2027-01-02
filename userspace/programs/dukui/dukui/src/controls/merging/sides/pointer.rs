// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer over the sides: the wheel, the bars, the ruler, the boxes, and
//! the lines, which a press picks and a drag picks several of.

use std::ops::Range;
use std::time::Duration;

use dukui_platform::CursorShape;
use dukui_render::geometry::{Point, Rect, Size};

use super::rows::Row;
use super::{Cursor, SidesWidget, moved};
use crate::controls::merging::link::End;
use crate::layout::{Bar, TRACK, edge_speed};
use crate::merging::{Kind, MergeEdit, Side};
use crate::widget::{EventCx, Handled, PointerButton, PointerEvent, PointerPhase, ScrollDelta};
use crate::window_tree::env::Direction;

/// How often the rows move while a drag is at an edge.
const EVERY: Duration = Duration::from_millis(16);

/// What a press began.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Began {
    Scrolling {
        down: bool,
        held: f64,
    },
    /// Ticks lines of one side of a region, from this row on.
    Ticking {
        region: usize,
        side: Side,
        from: usize,
        on: bool,
    },
    Picking,
}

/// A press that goes on.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    began: Began,
    at: Point,
    last: Duration,
    row: usize,
}

/// What is under a point of the rows.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Under {
    Box(Side),
    Line(Side),
    Nothing,
}

impl SidesWidget {
    /// The bar down or the one across, and the box it is in, where the text is
    /// longer that way than the view.
    pub(super) fn bar(&self, down: bool) -> Option<(Bar, Rect)> {
        let (length, content, offset) = if down {
            (self.view.height(), self.rows.len() as f64 * self.line_height(), self.scroll)
        } else {
            (self.text_room(), self.widest, self.across)
        };
        let limit = content - length;
        if limit <= 0.5 {
            return None;
        }
        // The bar across is under both lanes, which scroll together.
        let wider = if down { 1.0 } else { self.view.width() / length.max(1.0) };
        let (length, content) = (length * wider, content * wider);
        let bar = Bar { length, content, offset, limit, touchpad: false, down, across_track: 0.0 };
        let top = self.view.top();
        let size = Size::new(self.view.width() + TRACK, self.size.height - top);
        Some((bar, Rect::new(Point::new(0.0, top), size)))
    }

    /// The person scrolled: the result shows the same lines.
    pub(super) fn lead(&self) {
        if let Some(top) = self.top() {
            self.kind.link.lead(End::Sides, top);
        }
    }

    pub(super) fn wheel(&mut self, cx: &mut EventCx<'_>, scroll: &ScrollDelta) -> Handled {
        let by = scroll.delta();
        let slides = by.x != 0.0 && self.slide_to(self.across + by.x);
        let scrolls = by.y != 0.0 && self.scroll_to(self.scroll + by.y);
        if scrolls {
            self.lead();
        }
        if slides || scrolls {
            moved(cx);
            return Handled::Yes;
        }
        Handled::No
    }

    pub(super) fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        let at = pointer.position();
        match (pointer.phase(), pointer.button()) {
            (PointerPhase::Down, Some(PointerButton::Primary)) => self.press(cx, pointer),
            (PointerPhase::Move, _) if self.drag.is_some() => {
                self.drag_to(at);
                moved(cx);
                Handled::Yes
            }
            (PointerPhase::Up, Some(PointerButton::Primary)) if self.drag.is_some() => {
                self.drag_to(at);
                self.let_go(cx);
                Handled::Yes
            }
            (PointerPhase::Leave | PointerPhase::Cancel, _) => {
                self.drag = None;
                self.pointed = None;
                cx.repaint();
                Handled::No
            }
            (PointerPhase::Move | PointerPhase::Enter, _) => {
                let on_ruler = self.ruler().contains(at) && self.place_near(at).is_some();
                let under = self.under(at).map(|(_, under)| under);
                let presses = on_ruler || matches!(under, Some(Under::Box(_)));
                cx.set_cursor(if presses { CursorShape::Pointer } else { CursorShape::Default });
                self.pointed = Some(at);
                cx.repaint();
                Handled::No
            }
            _ => Handled::No,
        }
    }

    /// The row at `at`, and what of it is there.
    fn under(&self, at: Point) -> Option<(usize, Under)> {
        if !self.view.contains(at) {
            return None;
        }
        let shown = self.shown.iter().rev().find(|shown| shown.top <= at.y)?;
        let lane = self.lanes.iter().rposition(|lane| lane.left <= at.x)?;
        let cell = shown.cells.iter().find(|cell| cell.lane == lane && cell.side != Side::Base);
        let Some(cell) = cell else { return Some((shown.at, Under::Nothing)) };
        let is_place = matches!(self.draft().regions()[shown.row.region()].kind, Kind::Place(_));
        let on_box = is_place && at.x < self.lanes[lane].numbers;
        let under = if on_box { Under::Box(cell.side) } else { Under::Line(cell.side) };
        Some((shown.at, under))
    }

    fn press(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        let at = pointer.position();
        let held = [true, false].into_iter().find_map(|down| {
            let (bar, bounds) = self.bar(down)?;
            Some((down, bar.hold(bounds, at, Direction::LeftToRight)?))
        });
        let mut row = self.cursor.row;
        let began = if let Some((down, held)) = held {
            Began::Scrolling { down, held }
        } else if self.ruler().contains(at) {
            if let Some(region) = self.place_near(at) {
                self.send(cx, MergeEdit::go_to(region));
                // A press on the place that the person is at shows it as well.
                self.goal = Some(super::Goal::Region(region));
                moved(cx);
            }
            return Handled::Yes;
        } else {
            let Some((under_row, under)) = self.under(at) else { return Handled::No };
            row = under_row;
            match under {
                Under::Box(side) => {
                    let region = self.row(row).region();
                    let line = self.row(row).line(side);
                    let ticked =
                        line.is_some_and(|line| self.tick_of(region, side, line).is_some());
                    Began::Ticking { region, side, from: row, on: !ticked }
                }
                Under::Line(side) => {
                    let extends = pointer.modifiers().shift && side == self.cursor.side;
                    let from = if extends { self.cursor.from } else { row };
                    self.cursor = Cursor { side, row, from };
                    Began::Picking
                }
                Under::Nothing => return Handled::Yes,
            }
        };
        self.drag = Some(Drag { began, at, last: cx.now(), row });
        self.drag_to(at);
        moved(cx);
        Handled::Yes
    }

    fn drag_to(&mut self, at: Point) {
        let Some(mut drag) = self.drag else { return };
        drag.at = at;
        let y = at.y.clamp(self.view.top(), self.view.bottom() - 1.0);
        let row = self.shown.iter().rev().find(|shown| shown.top <= y).map(|shown| shown.at);
        drag.row = row.unwrap_or(drag.row);
        self.drag = Some(drag);
        match drag.began {
            Began::Scrolling { down, held } => {
                let Some((bar, bounds)) = self.bar(down) else { return };
                let to = bar.held_to(bounds, at, held, Direction::LeftToRight);
                if down {
                    if self.scroll_to(to) {
                        self.lead();
                    }
                } else {
                    self.slide_to(to);
                }
            }
            Began::Picking => self.cursor.row = drag.row,
            Began::Ticking { .. } => {}
        }
    }

    /// The rows that a drag over boxes went over, in its region.
    fn ticked_rows(&self) -> Option<(Side, bool, Range<usize>)> {
        let drag = self.drag?;
        let Began::Ticking { region, side, from, on } = drag.began else { return None };
        let own = self.rows.of_region(region);
        let row = drag.row.clamp(own.start, own.end - 1);
        Some((side, on, from.min(row)..from.max(row) + 1))
    }

    /// What a drag over boxes makes of the line of `side` in row `row`, while it
    /// lasts.
    pub(super) fn ticking(&self, row: usize, side: Side) -> Option<bool> {
        let (of, on, rows) = self.ticked_rows()?;
        (of == side && rows.contains(&row)).then_some(on)
    }

    fn let_go(&mut self, cx: &mut EventCx<'_>) {
        let ticked = self.ticked_rows();
        let Some(drag) = self.drag.take() else { return };
        match (drag.began, ticked) {
            (Began::Ticking { .. }, Some((side, on, rows))) => {
                self.cursor = Cursor { side, row: drag.row, from: drag.row };
                self.tick_rows(cx, side, rows, Some(on));
            }
            // A press on a line of a change goes to it.
            (Began::Picking, _) if self.cursor.picked().len() == 1 => self.go_here(cx),
            _ => {}
        }
        moved(cx);
    }

    /// Goes to the place of the line that the keyboard is at.
    pub(super) fn go_here(&self, cx: &mut EventCx<'_>) {
        let region = self.row(self.cursor.row).region();
        if self.draft().at() != Some(region)
            && self.draft().regions()[region].kind != Kind::Same
            && self.can.available
        {
            self.send(cx, MergeEdit::go_to(region));
        }
    }

    /// Where in the order of its place a line stands in the result: none for one
    /// that does not, and no number where the order is that of the sides.
    pub(super) fn tick_of(&self, region: usize, side: Side, line: usize) -> Option<Option<usize>> {
        let first = self.draft().regions()[region].lines.of(side).start as usize;
        self.draft().tick_of(region, (side, u32::try_from(line.checked_sub(first)?).ok()?))
    }

    /// Ticks the lines of `side` in `rows`, or takes their ticks away: as `on`
    /// says, or away when all have one. The rows are those of one place.
    pub(super) fn tick_rows(
        &self,
        cx: &mut EventCx<'_>,
        side: Side,
        rows: Range<usize>,
        on: Option<bool>,
    ) -> bool {
        let Some(region) = rows.clone().next().map(|at| self.row(at).region()) else {
            return false;
        };
        if !matches!(self.draft().regions()[region].kind, Kind::Place(_)) {
            return false;
        }
        let first = self.draft().regions()[region].lines.of(side).start as usize;
        let lines: Vec<(Side, u32)> = rows
            .map(|at| self.row(at))
            .filter(|row| matches!(row, Row::Lines { region: of, .. } if *of == region))
            .filter_map(|row| Some((side, u32::try_from(row.line(side)? - first).ok()?)))
            .collect();
        if lines.is_empty() {
            return false;
        }
        let ticked = self.draft().ticked(region);
        let on = on.unwrap_or_else(|| !lines.iter().all(|line| ticked.contains(line)));
        self.send(cx, MergeEdit::answer(region, self.draft().answer_with(region, &lines, on)));
        true
    }

    /// How fast the rows go by under a drag near an edge of the view or past
    /// it, in pixels a second.
    fn drag_speed(&self) -> Option<f64> {
        let drag = self.drag.as_ref().filter(|drag| drag.began == Began::Picking)?;
        let at = (drag.at.y - self.view.top()).clamp(0.0, self.view.height());
        edge_speed(at, self.view.height(), (self.scroll, self.limit()))
    }

    pub(super) fn drag_due(&self) -> Option<Duration> {
        self.drag_speed()?;
        self.drag.as_ref().map(|drag| drag.last + EVERY)
    }

    /// Scrolls under a drag near an edge.
    pub(super) fn drag_on(&mut self, now: Duration) -> bool {
        let Some(speed) = self.drag_speed() else { return false };
        let Some(drag) = &mut self.drag else { return false };
        // A window that was away has not been scrolled all the while.
        let passed = now.saturating_sub(drag.last).min(EVERY * 4).as_secs_f64();
        drag.last = now;
        let at = drag.at;
        let moves = self.scroll_to(self.scroll + speed * passed);
        self.drag_to(at);
        moves
    }
}
