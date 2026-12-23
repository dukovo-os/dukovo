// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The frame a person draws around items to choose them
//! (`Selecting::by_frame`), and what a press on the empty part of the
//! collection does.
//!
//! A press where there is no item, or past the end of the name of a row
//! that is not selected, may begin a frame: `ListWidget::frame` holds it
//! from the press, so that no drag of the row begins, and it shows once the
//! pointer has moved as far as a drag needs. The frame starts at a place of
//! the content, which scrolls, and ends at the pointer. What it touches is
//! found from the rows' heights alone, so rows no one has described are
//! chosen too, and is joined to the selection there was at the press, whose
//! keys the frame keeps: items that arrive meanwhile change nothing of it.
//!
//! When a press drags a row where it should draw, or the other way round,
//! look at [`ListWidget::frame_begins`]; when the wrong items are chosen,
//! at [`ListWidget::touched`].

use std::any::Any;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::Modifiers;
use dukui_tokens::Token;

use crate::element::Act;
use crate::host::DRAG_START;
use crate::layout::{Point, Rect, Size};
use crate::render::{Painter, StrokeStyle};
use crate::widget::{Event, EventCx, Handled, PaintCx, PointerButton, PointerEvent};
use crate::widget::{PointerKind, PointerPhase};
use crate::window_tree::env::Direction;

use super::choice::{Choice, Join};
use super::entries::Entry;
use super::source::{Gesture, Selects};
use super::widget::ListWidget;

/// How long two steps of the scroll are apart while the pointer is past an
/// edge: a refresh at 60 Hz.
const STEP: Duration = Duration::from_millis(16);

/// How fast the collection scrolls then, in logical pixels a second, for
/// each pixel that the pointer is past the edge, and the least and the most.
const SPEED_A_PIXEL: f64 = 12.0;
const SPEED: std::ops::RangeInclusive<f64> = 120.0..=4_000.0;

/// How far past the end of a row's name a press is still on the name.
const NAME_SLACK: f64 = 4.0;

/// How much of the accent's color the ground of the frame has.
const GROUND: f32 = 0.18;

/// A frame, from the press that may draw it.
pub(super) struct Frame {
    /// Where the press was: across from the side reading starts at, and down
    /// the content.
    from: Point,
    /// Where the pointer is in the collection, across from the same side.
    to: Point,
    /// The selection before the press, and how what the frame touches meets
    /// it; without it that is selected alone.
    beside: Option<(Rc<dyn Any>, Join)>,
    /// Whether the pointer has moved far enough for the frame to show.
    drawn: bool,
    /// The items it touched last.
    touched: Vec<Range<usize>>,
    /// When the collection last scrolled for a pointer past its edge.
    scrolled: Option<Duration>,
}

/// How a frame begun with `held` meets the selection there was.
fn join_of(held: Modifiers) -> Option<Join> {
    match held {
        Modifiers { shift: true, .. } => Some(Join::Add),
        Modifiers { control: true, .. } => Some(Join::Toggle),
        _ => None,
    }
}

impl ListWidget {
    /// `point` with its distance from the side that reading starts at.
    pub(super) fn read_from_start(&self, point: Point) -> Point {
        match self.direction {
            Direction::LeftToRight => point,
            Direction::RightToLeft => Point::new(self.viewport.width - point.x, point.y),
        }
    }

    /// Where the name of the row that a press is on is, from the list down:
    /// the place a frame's press is compared with.
    pub(super) fn pressed_name(&self, event: &Event) -> Option<Vec<usize>> {
        let Event::Pointer(pointer) = event else { return None };
        if pointer.phase() != PointerPhase::Down || !self.source.selecting().frame {
            return None;
        }
        let (entry @ Entry::Item(_), _) = self.under(pointer.position())? else { return None };
        let child = self.child_of(entry)?;
        let text = self.name_in(child, 0)?;
        Some(std::iter::once(child).chain(text.iter().copied()).collect())
    }

    /// Whether a drag from a primary press on `under` draws a frame: it is
    /// on no item, or past the end of the name of a row that is not
    /// selected. A finger's drag scrolls.
    fn frame_begins(
        &self,
        cx: &EventCx<'_>,
        pointer: &PointerEvent,
        under: Option<(Entry, usize)>,
    ) -> bool {
        let chooses = self.source.selecting().frame && self.source.selects() == Selects::Many;
        if !chooses || pointer.kind() == PointerKind::Touch {
            return false;
        }
        let Some((entry, _)) = under else { return true };
        let (Entry::Item(row), None, Some(snapshot)) = (entry, self.source.grid(), &self.snapshot)
        else {
            return false;
        };
        let x = pointer.position().x;
        let past = cx.sought().is_some_and(|name| match self.direction {
            Direction::LeftToRight => x > name.right() + NAME_SLACK,
            Direction::RightToLeft => x < name.left() - NAME_SLACK,
        });
        past && !self.source.selected(snapshot, row)
    }

    /// Notes a primary press that may draw a frame, before it changes the
    /// selection.
    pub(super) fn note_frame(
        &mut self,
        cx: &EventCx<'_>,
        pointer: &PointerEvent,
        under: Option<(Entry, usize)>,
    ) {
        self.frame = None;
        if !self.frame_begins(cx, pointer, under) {
            return;
        }
        let at = self.read_from_start(pointer.position());
        let joins = join_of(pointer.modifiers());
        self.frame = Some(Frame {
            from: Point::new(at.x, at.y + self.offset),
            to: at,
            beside: joins.and_then(|join| Some((self.source.selection()?, join))),
            drawn: false,
            touched: Vec::new(),
            scrolled: None,
        });
    }

    /// A primary press where there is no item. In a collection that frames
    /// choose in, a plain one selects nothing.
    pub(super) fn pressed_empty(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &PointerEvent,
    ) -> Handled {
        if !self.source.selecting().frame {
            return Handled::No;
        }
        if join_of(pointer.modifiers()).is_none() {
            self.select(cx, Gesture::Nothing);
        }
        Handled::Yes
    }

    /// What a move or a release does to the frame, if one is drawn.
    pub(super) fn frame_pointer(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &PointerEvent,
    ) -> Option<Handled> {
        match pointer.phase() {
            PointerPhase::Move => {
                let to = self.read_from_start(pointer.position());
                let offset = self.offset;
                let frame = self.frame.as_mut()?;
                frame.to = to;
                let far = (to.x - frame.from.x).hypot(to.y + offset - frame.from.y);
                if !frame.drawn && far < DRAG_START {
                    return None;
                }
                if !frame.drawn {
                    frame.drawn = true;
                    self.let_go_of_press();
                }
                if let Some(act) = self.follow_frame() {
                    cx.send(act);
                }
                cx.repaint();
                Some(Handled::Yes)
            }
            PointerPhase::Up if pointer.button() == Some(PointerButton::Primary) => {
                self.end_frame(cx)
            }
            PointerPhase::Cancel | PointerPhase::Leave => self.end_frame(cx),
            _ => None,
        }
    }

    /// Takes the frame away, and leaves what it chose.
    fn end_frame(&mut self, cx: &mut EventCx<'_>) -> Option<Handled> {
        let frame = self.frame.take()?;
        cx.repaint();
        frame.drawn.then_some(Handled::Yes)
    }

    /// Escape while a frame is drawn takes it away, and brings back the
    /// selection there was where the frame was added to it. Returns whether
    /// one was drawn.
    pub(super) fn cancel_frame(&mut self, cx: &mut EventCx<'_>) -> bool {
        let Some(frame) = self.frame.take_if(|frame| frame.drawn) else { return false };
        let back = Choice {
            items: &[],
            beside: frame.beside.as_ref().map(|(before, join)| (&**before, *join)),
            anchor: None,
        };
        if let Some(act) =
            self.snapshot.as_ref().and_then(|snapshot| self.source.choose(snapshot, &back))
        {
            cx.send(act);
        }
        cx.repaint();
        true
    }

    /// Whether a frame may be drawn from the last press, or is: the press
    /// drags nothing.
    pub(super) fn framing(&self) -> bool {
        self.frame.is_some()
    }

    /// Whether a frame is drawn now.
    pub(super) fn frame_drawn(&self) -> bool {
        self.frame.as_ref().is_some_and(|frame| frame.drawn)
    }

    /// Chooses what the frame touches, where that has changed: the command
    /// to send. The keyboard goes to the item at the pointer's end of it.
    pub(super) fn follow_frame(&mut self) -> Option<Act> {
        let frame = self.frame.as_ref().filter(|frame| frame.drawn)?;
        let end = Point::new(frame.to.x, frame.to.y + self.offset);
        let touched = self.touched(around(frame.from, end));
        if touched == frame.touched {
            return None;
        }
        let first = touched.first().map(|range| range.start);
        let last = touched.last().map(|range| range.end - 1);
        let (anchor, at) = if end.y < frame.from.y { (last, first) } else { (first, last) };
        let choice = Choice {
            items: &touched,
            beside: frame.beside.as_ref().map(|(before, join)| (&**before, *join)),
            anchor,
        };
        let act = self.source.choose(self.snapshot.as_ref()?, &choice);
        if let Some(at) = at {
            self.put_cursor(at);
        }
        if let Some(frame) = &mut self.frame {
            frame.touched = touched;
        }
        act
    }

    /// The items that `area` touches, in order: across from the side that
    /// reading starts at, and down the content.
    fn touched(&self, area: Rect) -> Vec<Range<usize>> {
        let rows = self.inset..self.inset + self.rows_width();
        let (top, bottom) = (area.top().max(self.inset), area.bottom());
        let beside = area.right() < rows.start || area.left() > rows.end;
        if self.entries.len() == 0 || beside || bottom < top || top >= self.entries.bottom() {
            return Vec::new();
        }
        let (first, last) = (self.entries.at(top), self.entries.at(bottom));
        let rows = self.rows_between(first, last);
        let (Some(grid), Some(snapshot)) = (self.source.grid(), &self.snapshot) else {
            return rows;
        };
        let cells = self.across.touched(area.left() - self.inset, area.right() - self.inset);
        let mut touched: Vec<Range<usize>> = Vec::new();
        for row in rows.into_iter().flatten().filter(|row| !self.in_gap_under(*row, top)) {
            for cell in cells.start..cells.end.min(grid.held(snapshot, row)) {
                let item = self.source.item_of(snapshot, row, cell);
                match touched.last_mut() {
                    Some(range) if range.end == item => range.end += 1,
                    _ => touched.push(item..item + 1),
                }
            }
        }
        // Rows filled down first hold items that are not in a row.
        touched.sort_unstable_by_key(|range| range.start);
        touched
    }

    /// Whether an area that starts at `top`, down the content, starts under
    /// the cells of the grid's row `row`, in the room before the next one.
    pub(super) fn in_gap_under(&self, row: usize, top: f64) -> bool {
        self.entries.index_of(Entry::Item(row)).is_some_and(|at| {
            top >= self.entries.top(at) + self.entries.height(at) - self.across.gap
        })
    }

    /// The rows among the entries from `first` to `last`, in order.
    fn rows_between(&self, first: usize, last: usize) -> Vec<Range<usize>> {
        if self.entries.sections() == 0 {
            let whole = first..last + 1;
            return vec![whole];
        }
        let shown = (0..self.entries.sections()).filter(|section| !self.entries.folded(*section));
        shown
            .filter_map(|section| {
                let rows = self.entries.section_items(section);
                let start = self.entries.index_of(Entry::Header(section))? + 1;
                let from = first.saturating_sub(start);
                let to = (last + 1).saturating_sub(start).min(rows.len());
                (from < to).then(|| rows.start + from..rows.start + to)
            })
            .collect()
    }

    /// How far the pointer of the frame is past the top edge, below 0, or
    /// the bottom one, while there is more to scroll to there.
    fn past_edge(&self) -> f64 {
        let Some(frame) = self.frame.as_ref().filter(|frame| frame.drawn) else { return 0.0 };
        let past = if frame.to.y < 0.0 {
            frame.to.y
        } else {
            (frame.to.y - self.viewport.height).max(0.0)
        };
        let more = if past < 0.0 { self.offset > 0.0 } else { self.offset < self.limit };
        if more { past } else { 0.0 }
    }

    /// When the collection next scrolls for the frame's pointer.
    pub(super) fn frame_due(&self) -> Option<Duration> {
        let frame = self.frame.as_ref()?;
        (self.past_edge() != 0.0)
            .then(|| frame.scrolled.map_or(Duration::ZERO, |scrolled| scrolled + STEP))
    }

    /// Scrolls as far as the frame's pointer asks for by `now`. Returns
    /// whether it is past an edge.
    pub(super) fn scroll_for_frame(&mut self, now: Duration) -> bool {
        let past = self.past_edge();
        let Some(frame) = self.frame.as_mut().filter(|_| past != 0.0) else { return false };
        let since = frame.scrolled.replace(now).map_or(STEP, |last| now.saturating_sub(last));
        // A step that comes late, as after a slow frame, does not leap.
        let since = since.min(4 * STEP).as_secs_f64();
        let speed = (past.abs() * SPEED_A_PIXEL).clamp(*SPEED.start(), *SPEED.end());
        self.coasting.rested();
        self.offset = (self.offset + past.signum() * speed * since).clamp(0.0, self.limit);
        true
    }

    /// Draws the frame over the rows.
    pub(super) fn paint_frame(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(frame) = self.frame.as_ref().filter(|frame| frame.drawn) else { return };
        let bounds = cx.bounds();
        let from = Point::new(frame.from.x, frame.from.y - self.offset);
        let mut area = around(from, frame.to);
        if self.direction == Direction::RightToLeft {
            area.origin.x = self.viewport.width - area.right();
        }
        area.origin.x += bounds.left();
        area.origin.y += bounds.top();
        let Some(shown) = area.intersect(&bounds) else { return };
        let (ground, line) = (cx.color(Token::Accent), cx.color_named("focus"));
        cx.paint_over(painter, (cx.serial(), shown), |painter| {
            painter.fill(&shown, ground.with_alpha(GROUND));
            painter.stroke(&shown.inset(0.5), line, &StrokeStyle::new(1.0));
        });
    }
}

/// The rectangle with a corner at `one` and the opposite one at `other`.
fn around(one: Point, other: Point) -> Rect {
    let corner = Point::new(one.x.min(other.x), one.y.min(other.y));
    Rect::new(corner, Size::new((one.x - other.x).abs(), (one.y - other.y).abs()))
}
