// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Rows wider than the view (`.wide()`), as a log's lines and a table with
//! many columns have: they keep their width and scroll sideways as one.
//!
//! The list keeps one offset across for all its rows, beside the one down.
//! How wide the rows are a table says by its columns
//! ([`ListSource::rows_width`](super::source::ListSource::rows_width)). In
//! a list the widest row says it, and nobody knows that one before it is
//! described: the width grows as wider rows come near the view, and starts
//! anew with other rows. So a bar whose thumb gets shorter as the person
//! scrolls down is no fault. While they hold the thumb it stays as it is
//! under their hand, and what is wider counts once they let go.
//!
//! What marks a row, as the ground of a selected one, is as wide as the view
//! and stays where it is while the row moves over it. The headers of
//! sections stay too, and so does the cell that names a table's row
//! (`table/shared.rs`). A row draws no more of its letters than are in view
//! (`Painter::glyphs`), however long it is.
//!
//! The render thread moves the rows down alone, so a scroll across has no
//! coast, as that of a `scroll(..).both()` has none.

use dukui_platform::{Key, Named};
use dukui_tokens::Token;

use crate::layout::{Bar, Edge, Point, Rect, Size, TRACK, Vector, paint_bar};
use crate::render::Painter;
use crate::widget::{
    Constraints, EventCx, Handled, KeyEvent, LayoutCx, PaintCx, PointerButton, PointerEvent,
    PointerPhase, notch,
};
use crate::window_tree::env::Direction;

use super::entries::Entry;
use super::widget::{ListWidget, SLACK};

/// What the number of the slim bar's layer differs by from that of the
/// list's node.
const BAR_LAYER: u64 = 1 << 61;

/// Where a list's rows are across.
#[derive(Default)]
pub(super) struct Wide {
    /// How far the rows are moved from the side that reading starts at.
    offset: f64,
    /// The farthest they move.
    limit: f64,
    /// How wide they are.
    width: f64,
    /// How wide each child was measured.
    widths: Vec<f64>,
    /// The offset on whole device pixels, where the rows are placed.
    at: f64,
    /// How far they were moved before the layout pass of this number held
    /// them to what it allowed: a pass may lay the list out twice, wider at
    /// first.
    before: Option<(u64, f64)>,
    /// The height that the mouse's bar takes under the rows.
    pub(super) track: f64,
    /// The edge `cx.scroll_to` asked for, for the next layout.
    asked: Option<Edge>,
    /// How far along the bar's thumb the pointer holds it.
    grab: Option<f64>,
}

impl ListWidget {
    /// Forgets how wide the rows were, as others are read or their letters
    /// change size.
    pub(super) fn forget_width(&mut self) {
        self.wide.width = 0.0;
    }

    /// Has nothing to scroll sideways, as the list, `room` wide, shows no row.
    pub(super) fn end_across(&mut self, room: f64) {
        self.wide = Wide::default();
        self.source.moved_across(-self.check_room(), room, &mut []);
    }

    /// How far the rows are moved across, and how wide the widest is.
    pub(super) fn across_now(&self) -> (f64, f64) {
        (self.wide.at, self.wide.width.max(self.rows_width()))
    }

    /// Moves the place `area` of the row that the child `child` shows across,
    /// which is as wide as that row is.
    pub(super) fn moved_place(&self, child: usize, area: &mut Rect) {
        area.origin.x -= self.wide.at;
        area.size.width = self.wide.widths[child];
    }

    /// The room a child that shows `entry` is measured in, where rows have
    /// `rows` across.
    pub(super) fn room_for(&self, entry: Entry, rows: f64) -> Constraints {
        let (mut least, mut most) = (rows, rows);
        if self.look.wide && matches!(entry, Entry::Item(_)) {
            most = f64::INFINITY;
            if self.columns_width(rows).is_some() {
                (least, most) = (self.wide.width, self.wide.width);
            }
        }
        Constraints { min: Size::new(least, 0.0), max: Size::new(most, f64::INFINITY) }
    }

    /// How wide the rows of a table are, whose view has `rows` across.
    fn columns_width(&self, rows: f64) -> Option<f64> {
        let checks = self.check_room();
        Some(self.source.rows_width((rows - checks).max(0.0))? + checks)
    }

    /// Measures the children that show rows and headers, in rows that have
    /// `rows` across, and notes the widest. Returns their heights.
    pub(super) fn measure_children(&mut self, cx: &mut LayoutCx<'_>, rows: f64) -> Vec<f64> {
        if self.look.wide
            && let Some(width) = self.columns_width(rows)
        {
            self.wide.width = width;
            self.hold_across(cx, rows);
        }
        let children = self.shown.len().min(cx.len());
        let sizes: Vec<Size> = (0..children)
            .map(|child| cx.measure(child, self.room_for(self.shown[child], rows)))
            .collect();
        if self.look.wide {
            let widest = sizes.iter().map(|size| size.width).fold(0.0, f64::max);
            if self.wide.grab.is_none() {
                self.wide.width = self.wide.width.max(widest);
            }
            self.wide.widths = sizes.iter().map(|size| size.width).collect();
        }
        sizes.into_iter().map(|size| size.height).collect()
    }

    /// Holds the rows to how far they scroll across with `rows` in view.
    /// Returns whether the bar under them came or went, so that they have
    /// another height to show in.
    pub(super) fn hold_across(&mut self, cx: &mut LayoutCx<'_>, rows: f64) -> bool {
        let wide = &mut self.wide;
        match wide.before {
            Some((pass, offset)) if pass == cx.pass_number() => wide.offset = offset,
            _ => wide.before = Some((cx.pass_number(), wide.offset)),
        }
        let over = wide.width - rows;
        wide.limit = if over > SLACK { over } else { 0.0 };
        match wide.asked {
            Some(Edge::End) => wide.offset = wide.limit,
            Some(_) => wide.offset = 0.0,
            None => {}
        }
        wide.offset = wide.offset.clamp(0.0, wide.limit);
        wide.at = (wide.offset * cx.scale()).round() / cx.scale();
        let track = if wide.limit > 0.0 && !self.touchpad { TRACK } else { 0.0 };
        let changed = track != wide.track;
        wide.track = track;
        self.source.moved_across(self.wide.at - self.check_room(), rows, cx.children);
        changed
    }

    /// Has the next layout show the rows' start or end.
    pub(super) fn ask_across(&mut self, edge: Edge) {
        self.wide.asked = Some(edge);
    }

    /// Notes that the layout did what [`ListWidget::ask_across`] asked.
    pub(super) fn answered_across(&mut self) {
        if self.wide.asked.take().is_some() {
            self.wide.before = None;
        }
    }

    /// Moves the rows across by `by`, toward their end where that is more
    /// than zero. Returns whether they moved.
    pub(super) fn push_across(&mut self, cx: &mut EventCx<'_>, by: f64) -> bool {
        let wanted = (self.wide.offset + by).clamp(0.0, self.wide.limit);
        if !self.look.wide || wanted == self.wide.offset {
            return false;
        }
        self.wide.offset = wanted;
        cx.relayout();
        true
    }

    /// Moves the rows across as a wheel turned sideways or fingers say.
    pub(super) fn scrolled_across(&mut self, cx: &mut EventCx<'_>, by: f64) -> bool {
        let from_start = if cx.direction() == Direction::RightToLeft { -by } else { by };
        self.push_across(cx, from_start)
    }

    /// Left and Right move the rows across as a notch of the wheel does, and
    /// with Ctrl to their start and their end.
    pub(super) fn across_key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        if held.shift || self.wide.limit <= 0.0 {
            return Handled::No;
        }
        let right = matches!(key.key(), Key::Named(Named::Right));
        let to_end = right == (cx.direction() == Direction::LeftToRight);
        let by = if held.control { self.wide.limit } else { notch() };
        self.push_across(cx, if to_end { by } else { -by });
        Handled::Yes
    }

    /// Moves the rows across so that what starts `start` past the start of
    /// their view and is `width` wide shows, beside the cell that stays.
    /// What is wider than the view is left as it is. Returns whether they
    /// moved.
    pub(crate) fn bring_across(&mut self, start: f64, width: f64) -> bool {
        let still = self.source.stays_across();
        let (view, end) = (self.rows_width(), start + width);
        if !self.look.wide || width > view - still || (start >= 0.0 && end <= still) {
            return false;
        }
        let by = if start < still { start - still } else { (end - view).max(0.0) };
        let wanted = (self.wide.offset + by).clamp(0.0, self.wide.limit);
        let moved = (wanted - self.wide.offset).abs() > SLACK;
        self.wide.offset = wanted;
        moved
    }

    /// How far the rows are scrolled, both ways.
    pub(super) fn scrolled_to(&self) -> Vector {
        self.scroll_vector(self.offset) + Vector::new(self.wide.offset, 0.0)
    }

    /// The bar under the rows, while they are wider than the view.
    pub(super) fn across_bar(&self) -> Option<Bar> {
        let length = self.viewport.width - self.track;
        (self.look.wide && self.wide.limit > 0.0).then_some(Bar {
            length,
            content: length + self.wide.limit,
            offset: self.wide.at,
            limit: self.wide.limit,
            touchpad: self.touchpad,
            down: false,
            across_track: self.track,
        })
    }

    /// What a press, a move or a release of the primary button does on the
    /// bar under the rows, if it is for that.
    pub(super) fn across_pointer(
        &mut self,
        cx: &mut EventCx<'_>,
        pointer: &PointerEvent,
    ) -> Option<Handled> {
        match pointer.phase() {
            PointerPhase::Up | PointerPhase::Cancel => {
                self.wide.grab.take()?;
                cx.relayout();
                return Some(Handled::Yes);
            }
            PointerPhase::Move if self.wide.grab.is_some() => {}
            PointerPhase::Down if pointer.button() == Some(PointerButton::Primary) => {}
            _ => return None,
        }
        let bar = self.across_bar().filter(|bar| !bar.touchpad)?;
        let track = bar.track(Rect::new(Point::default(), self.outer()), cx.direction());
        let along = bar.along(track, pointer.position(), cx.direction());
        let (length, start) = bar.thumb();
        let travel = (bar.length - length).max(f64::MIN_POSITIVE);
        if let Some(inside) = self.wide.grab {
            self.push_across(cx, (along - inside) / travel * bar.limit - self.wide.offset);
            return Some(Handled::Yes);
        }
        if !track.contains(pointer.position()) {
            return None;
        }
        if (start..start + length).contains(&along) {
            self.wide.grab = Some(along - start);
        } else {
            let page = self.rows_width() - self.source.stays_across();
            self.push_across(cx, if along < start { -page } else { page });
        }
        Some(Handled::Yes)
    }

    /// Whether the child that shows a row or a header does so at `at` of the
    /// widget: rows wider than the view go on under the bars, and the header
    /// at the top is over the rows.
    pub(super) fn shows_row_at(&self, child: usize, at: Point) -> bool {
        if child >= self.shown.len() {
            return true;
        }
        let place = self.read_from_start(at);
        let header = self.pinned.filter(|header| *header != child).map(|header| self.shown[header]);
        if header.is_some() && self.entry_at(place.y) == header {
            return false;
        }
        let rows = self.inset..self.inset + self.rows_width();
        !self.look.wide || (rows.contains(&place.x) && place.y < self.viewport.height)
    }

    /// Where the rows' view is across, in the window.
    pub(super) fn rows_across(&self, cx: &PaintCx<'_>) -> Rect {
        let rows = Size::new(self.rows_width(), 0.0);
        let mut place = self.placed(Rect::new(Point::new(self.inset, 0.0), rows));
        place.origin.x += cx.bounds().left();
        place
    }

    /// Where the ground of the child `child` is in the window: that of a row
    /// wider than the view is as wide as the view.
    pub(super) fn ground_of(&self, cx: &PaintCx<'_>, child: usize) -> Option<Rect> {
        let mut place = cx.child_place(child)?;
        if self.look.wide && matches!(self.shown.get(child), Some(Entry::Item(_))) {
            let across = self.rows_across(cx);
            place.origin.x = across.left();
            place.size.width = across.width();
        }
        Some(place)
    }

    /// Calls `draw` to draw what is in the rows, of which only what is in
    /// view across shows.
    pub(super) fn in_rows(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        draw: impl FnOnce(&mut Painter<'_>),
    ) {
        if !self.look.wide {
            return draw(painter);
        }
        let (across, seen) = (self.rows_across(cx), painter.visible());
        let from = Point::new(across.left(), seen.top());
        painter.only(Rect::new(from, Size::new(across.width(), seen.height())), draw);
    }

    /// Draws the bar under the rows. A slim one lies over them, and with
    /// them over what the list draws into `painter`.
    pub(super) fn paint_across_bar(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(bar) = self.across_bar() else { return };
        let bounds = cx.bounds();
        let track = bar.track(bounds, cx.direction());
        if bar.touchpad {
            cx.paint_over(painter, (cx.serial() ^ BAR_LAYER, track), |painter| {
                paint_bar(cx, painter, bounds, &bar, true);
            });
            return;
        }
        if self.track > 0.0 {
            let left = match cx.direction() {
                Direction::LeftToRight => track.right(),
                Direction::RightToLeft => bounds.left(),
            };
            let size = Size::new(self.track, track.height());
            let corner = Rect::new(Point::new(left, track.top()), size);
            painter.fill(&corner, cx.color(Token::Sunken));
        }
        paint_bar(cx, painter, bounds, &bar, true);
    }
}
