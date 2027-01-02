// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the pointer does. A press begins one thing, by where it is: it holds a
//! bar, ticks lines, chooses them by their numbers, presses a button or
//! selects text. What it began goes on until the pointer is let go, and only
//! then is a command sent, with every line that was gone over.

use std::ops::Range;
use std::time::Duration;

use dukui_platform::CursorShape;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_text::edit::{Intent, Unit};

use super::does::Does;
use super::page::ShownRow;
use super::rows::RowKind;
use super::widget::{VersionsWidget, moved};
use crate::layout::{Bar, TRACK, edge_speed};
use crate::versions::Side;
use crate::widget::{EventCx, Handled, PointerButton, PointerEvent, PointerPhase, ScrollDelta};
use crate::window_tree::env::Direction;

/// How often a drag near an edge scrolls.
const EVERY: Duration = Duration::from_millis(16);

/// What a press began.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Began {
    /// Ticks the changed lines from this row on, or takes their ticks away.
    /// In a lane of one side, only the lines of that.
    Ticking {
        from: usize,
        side: Option<Side>,
        on: bool,
    },
    /// Chooses lines of a side from this row on.
    Choosing {
        from: usize,
        side: Side,
    },
    /// Presses a button, if it is let go over it.
    Pressing(Does),
    Selecting,
    /// Holds the thumb of a bar, the one down or the one across, this far
    /// along it.
    Scrolling {
        down: bool,
        held: f64,
    },
}

/// A press that is not over.
#[derive(Clone, Debug)]
pub(super) struct Drag {
    pub(super) began: Began,
    /// Where the pointer is, in the widget.
    at: Point,
    /// When the rows last moved under it.
    last: Duration,
    /// The row it is over, or was over last.
    pub(super) row: usize,
}

/// What is under a point.
#[derive(Clone, Debug, PartialEq)]
enum Under {
    /// The box of a line, in the lane of one side or of both.
    Box(Option<Side>),
    Number(Side),
    Button(Does),
    Text(Side),
    Nothing,
}

impl Drag {
    /// The rows that the drag went over, when it ticks lines or chooses them.
    pub(super) fn rows(&self) -> Option<Range<usize>> {
        match self.began {
            Began::Ticking { from, .. } | Began::Choosing { from, .. } => {
                Some(from.min(self.row)..from.max(self.row) + 1)
            }
            _ => None,
        }
    }
}

impl VersionsWidget {
    /// The bar down or the one across, and the box it is in, where the text is
    /// longer that way than the view.
    pub(super) fn bar(&self, down: bool) -> Option<(Bar, Rect)> {
        let (length, content, offset) = if down {
            (self.view.height(), self.heights.total(), self.scrolled())
        } else {
            (self.text_room(), self.widest, self.across)
        };
        let limit = content - length;
        if limit <= 0.5 || !self.scrolls {
            return None;
        }
        // The bar across is under both lanes, which scroll together: it is as
        // much longer than what shows of a line as what it stands for.
        let wider = if down { 1.0 } else { self.view.width() / length.max(1.0) };
        let (length, content) = (length * wider, content * wider);
        let bar = Bar { length, content, offset, limit, touchpad: false, down, across_track: 0.0 };
        // The bar down is at the end of the lines, which read from the left.
        let top = self.view.top();
        let size = Size::new(self.view.width() + TRACK, self.size.height - top);
        Some((bar, Rect::new(Point::new(0.0, top), size)))
    }

    /// Scrolls sideways so that the text begins at `across`.
    pub(super) fn slide_to(&mut self, across: f64) -> bool {
        let before = self.across;
        self.across = across.clamp(0.0, (self.widest - self.text_room()).max(0.0));
        self.across != before
    }

    /// A wheel or a touchpad.
    pub(super) fn scroll(&mut self, cx: &mut EventCx<'_>, scroll: &ScrollDelta) -> Handled {
        let by = scroll.delta();
        let slides = by.x != 0.0 && self.bar(false).is_some() && self.slide_to(self.across + by.x);
        let scrolls = self.scrolls && by.y != 0.0 && self.scroll_to(self.scrolled() + by.y);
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
                self.drag_to(at, cx.now());
                moved(cx);
                Handled::Yes
            }
            (PointerPhase::Up, Some(PointerButton::Primary)) if self.drag.is_some() => {
                self.drag_to(at, cx.now());
                self.let_go(cx, at);
                Handled::Yes
            }
            (PointerPhase::Leave | PointerPhase::Cancel, _) => {
                let was = (self.drag.take().is_some(), self.pointed.take().is_some());
                if was != (false, false) {
                    cx.repaint();
                }
                Handled::No
            }
            (PointerPhase::Move | PointerPhase::Enter, _) => {
                let under = self.under(at).map_or(Under::Nothing, |(_, under)| under);
                cx.set_cursor(match under {
                    Under::Text(_) => CursorShape::Text,
                    Under::Number(_) if self.kind.on_choose.is_some() => CursorShape::Pointer,
                    // What is pressed is drawn as a link is.
                    Under::Button(ref does) if !matches!(does, Does::TickPart(_)) => {
                        CursorShape::Pointer
                    }
                    _ => CursorShape::Default,
                });
                let pointed = matches!(under, Under::Box(_) | Under::Button(_)).then_some(at);
                if self.pointed.is_some() || pointed.is_some() {
                    self.pointed = pointed;
                    cx.repaint();
                }
                Handled::No
            }
            _ => Handled::No,
        }
    }

    /// The row in view at `at`, and what of it is there.
    fn under(&self, at: Point) -> Option<(&ShownRow, Under)> {
        if !self.view.contains(at) {
            return None;
        }
        let shown = self.shown.iter().rev().find(|shown| shown.top <= at.y)?;
        // A press on a note is the note's.
        if at.y >= shown.top + shown.height {
            return None;
        }
        if !shown.row.has_text() {
            let on = shown.controls.iter().find(|control| control.place.contains(at));
            return Some((shown, on.map_or(Under::Nothing, |on| Under::Button(on.does.clone()))));
        }
        let lane = self.lanes.iter().rev().find(|lane| lane.left <= at.x)?;
        if at.x < lane.numbers {
            let changed = matches!(shown.row.kind, RowKind::Changed(_));
            let has_line = lane.side.is_none_or(|side| shown.row.line(side).is_some());
            let has_box = changed && has_line && lane.boxes.is_some();
            return Some((shown, if has_box { Under::Box(lane.side) } else { Under::Nothing }));
        }
        let side = lane.side.unwrap_or(match at.x {
            x if x < lane.old.unwrap_or(0.0) => Side::Old,
            x if x < lane.sign => Side::New,
            _ if shown.row.new.is_some() => Side::New,
            _ => Side::Old,
        });
        if shown.row.line(side).is_none() {
            return Some((shown, Under::Nothing));
        }
        let under = if at.x < lane.sign { Under::Number(side) } else { Under::Text(side) };
        Some((shown, under))
    }

    /// Whether the pointer is over the box of the line of `side` in row `row`.
    pub(super) fn points_at_box(&self, row: usize, side: Side) -> bool {
        self.pointed.and_then(|at| self.under(at)).is_some_and(|(shown, under)| {
            shown.at == row && matches!(under, Under::Box(of) if of.is_none_or(|of| of == side))
        })
    }

    fn press(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        let at = pointer.position();
        let held = [true, false].into_iter().find_map(|down| {
            let (bar, bounds) = self.bar(down)?;
            Some((down, bar.hold(bounds, at, Direction::LeftToRight)?))
        });
        if let Some((down, held)) = held {
            let began = Began::Scrolling { down, held };
            self.drag = Some(Drag { began, at, last: cx.now(), row: self.cursor.row });
            self.drag_to(at, cx.now());
            moved(cx);
            return Handled::Yes;
        }
        let Some((shown, under)) = self.under(at) else { return Handled::No };
        let row = shown.at;
        let extend = pointer.modifiers().shift;
        let began = match under {
            Under::Box(side) => {
                let lines = self.changed_in(row..row + 1, side);
                Began::Ticking { from: row, side, on: !self.has_ticked(&lines) }
            }
            Under::Number(side) if self.kind.on_choose.is_some() => {
                Began::Choosing { from: row, side }
            }
            Under::Number(side) | Under::Text(side) => {
                self.begin_selecting(cx, pointer, (row, side), extend);
                Began::Selecting
            }
            Under::Button(does) => Began::Pressing(does),
            Under::Nothing => return Handled::Yes,
        };
        self.drag = Some(Drag { began, at, last: cx.now(), row });
        moved(cx);
        Handled::Yes
    }

    /// Puts the cursor where the press is, or selects a word or a line there.
    fn begin_selecting(
        &mut self,
        cx: &EventCx<'_>,
        pointer: &PointerEvent,
        (row, side): (usize, Side),
        extend: bool,
    ) {
        let position = pointer.position();
        let count = self.clicks.press(position, pointer.time());
        let extend = extend && side == self.cursor.side;
        self.cursor.side = side;
        self.cursor.row = row;
        self.cursor.across = None;
        if !extend {
            self.cursor.from = row;
        }
        let Some(at) = self.in_text(row, position) else { return };
        let versions = &self.kind.versions;
        let text = versions.text(side);
        let mut layouts = self.texts.of(versions, side);
        let place = Intent::Place { at, extend };
        self.cursor.editing.act(place, text, &mut layouts, cx.now());
        if count > 1 {
            let unit = if count == 2 { Unit::Word } else { Unit::Paragraph };
            let head = self.cursor.editing.selections()[0].head;
            let select = Intent::Select(unit, head);
            self.cursor.editing.act(select, text, &mut layouts, cx.now());
        }
    }

    /// Where `at`, a point of the widget, is in the heights and widths of the
    /// cursor's side, for row `row`, which is in view.
    fn in_text(&mut self, row: usize, at: Point) -> Option<Point> {
        let side = self.cursor.side;
        let line = self.rows.row(row).line(side)?;
        let shown = self.shown.iter().find(|shown| shown.at == row)?;
        let lane = self.lanes[(self.lanes.len() - 1).min(side as usize)];
        let down = (at.y - shown.top).clamp(0.0, shown.height - 0.5);
        let top = self.texts.top(&self.kind.versions, side, line);
        Some(Point::new(at.x - lane.text + self.across, top + down))
    }

    /// The row in view nearest to the height `y`.
    fn row_near(&self, y: f64) -> Option<usize> {
        let found = self.shown.iter().rev().find(|shown| shown.top <= y).or(self.shown.first());
        found.map(|shown| shown.at)
    }

    /// The press goes on, with the pointer at `at`.
    fn drag_to(&mut self, at: Point, now: Duration) {
        let row = self.row_near(at.y.clamp(self.view.top(), self.view.bottom() - 1.0));
        let Some(drag) = &mut self.drag else { return };
        drag.at = at;
        drag.row = row.unwrap_or(drag.row);
        let row = drag.row;
        match drag.began {
            Began::Scrolling { down, held } => {
                let Some((bar, bounds)) = self.bar(down) else { return };
                let to = bar.held_to(bounds, at, held, Direction::LeftToRight);
                if down {
                    self.scroll_to(to);
                } else {
                    self.slide_to(to);
                }
            }
            Began::Selecting => self.select_to(row, at, now),
            _ => {}
        }
    }

    /// Selects from where the press began to the pointer.
    fn select_to(&mut self, row: usize, at: Point, now: Duration) {
        let side = self.cursor.side;
        self.cursor.row = row;
        if let Some(to) = self.in_text(row, at) {
            let versions = &self.kind.versions;
            let mut layouts = self.texts.of(versions, side);
            let drag = Intent::Drag { to };
            self.cursor.editing.act(drag, versions.text(side), &mut layouts, now);
            return;
        }
        self.select_short_of(row >= self.cursor.from);
    }

    /// The pointer is let go at `at`: what was begun is done.
    fn let_go(&mut self, cx: &mut EventCx<'_>, at: Point) {
        let Some(drag) = self.drag.take() else { return };
        let rows = drag.rows();
        match (drag.began, rows) {
            (Began::Ticking { side, on, .. }, Some(rows)) => {
                let lines = self.changed_in(rows, side);
                self.cursor.row = drag.row;
                self.collapse();
                self.does(cx, &Does::Tick(lines, on));
            }
            (Began::Choosing { side, .. }, Some(rows)) => {
                if let Some(lines) = self.lines_in(rows, side) {
                    self.does(cx, &Does::Choose(side, lines));
                }
            }
            (Began::Pressing(does), _) => {
                if self.under(at).is_some_and(|(_, under)| under == Under::Button(does.clone())) {
                    self.does(cx, &does);
                }
            }
            (Began::Selecting, _) => self.offer(cx),
            _ => {}
        }
        moved(cx);
    }

    /// How fast the rows go by under a drag near an edge of the view or past
    /// it, in pixels a second.
    fn drag_speed(&self) -> Option<f64> {
        let drag = self.drag.as_ref()?;
        if matches!(drag.began, Began::Pressing(_) | Began::Scrolling { .. }) || !self.scrolls {
            return None;
        }
        let at = (drag.at.y - self.view.top()).clamp(0.0, self.view.height());
        edge_speed(at, self.view.height(), (self.scrolled(), self.limit()))
    }

    pub(super) fn drag_due(&self) -> Option<Duration> {
        self.drag_speed()?;
        self.drag.as_ref().map(|drag| drag.last + EVERY)
    }

    /// Scrolls under a drag near an edge. The layout that follows lets the
    /// drag go on over the rows that came ([`VersionsWidget::carry_on`]).
    pub(super) fn drag_on(&mut self, now: Duration) -> bool {
        let Some(speed) = self.drag_speed() else { return false };
        let Some(drag) = &mut self.drag else { return false };
        // A window that was away has not been scrolled all the while.
        let passed = now.saturating_sub(drag.last).min(EVERY * 4).as_secs_f64();
        drag.last = now;
        self.scroll_to(self.scrolled() + speed * passed)
    }

    /// Takes a drag on over the rows that a layout brought under it.
    pub(super) fn carry_on(&mut self) {
        if let Some(Drag { began, at, last, .. }) = self.drag.clone()
            && !matches!(began, Began::Scrolling { .. })
        {
            self.drag_to(at, last);
        }
    }

    /// What a drag over boxes makes of the line of `side` in row `row`, while
    /// it lasts.
    pub(super) fn ticking(&self, row: usize, side: Side) -> Option<bool> {
        let drag = self.drag.as_ref()?;
        let Began::Ticking { side: of, on, .. } = drag.began else { return None };
        let has_it = drag.rows()?.contains(&row) && of.is_none_or(|of| of == side);
        has_it.then_some(on)
    }
}
