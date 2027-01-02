// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Draws the rows that are no text, the headings and the folds, with what they
//! offer: a box, words to press, and the ring around what the keyboard is at.

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;

use super::does::Does;
use super::page::{BAR, Control, ShownRow};
use super::paint::moved;
use super::rows::RowKind;
use super::widget::VersionsWidget;
use crate::TickState;
use crate::controls::look::{DIMMED, Touch, readable};
use crate::controls::toggle::paint_box;
use crate::render::Painter;
use crate::style::Token;
use crate::widget::PaintCx;

impl VersionsWidget {
    /// A heading or a fold.
    pub(super) fn paint_bar_row(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        corner: Point,
        shown: &ShownRow,
    ) {
        let at = Point::new(corner.x, corner.y + shown.top);
        let place = Rect::new(at, Size::new(self.view.width(), BAR));
        painter.fill(&place, cx.color(Token::Sunken));
        if cx.high_contrast() {
            // Its ground is that of the lines there.
            let size = Size::new(place.width(), 1.0);
            for top in [place.top(), place.bottom() - 1.0] {
                let line = Rect::new(Point::new(at.x, top), size);
                painter.fill(&line, cx.color(Token::Border));
            }
        }
        if let Some((_, words, at)) = &shown.words {
            let down = (BAR - words.size().height) / 2.0;
            let at = Point::new(corner.x + at.x, corner.y + at.y + down);
            let ink = readable(cx.color(Token::Muted), cx.color(Token::Sunken));
            words.paint(painter, at, ink, Antialias::Gray);
        }
        for (number, control) in shown.controls.iter().enumerate() {
            self.paint_control(cx, painter, corner, shown, (number, control));
        }
    }

    fn paint_control(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        corner: Point,
        shown: &ShownRow,
        (number, control): (usize, &Control),
    ) {
        let mark = self.lanes[0].box_at(shown.top, BAR).filter(|_| control.words.is_none());
        let place = mark.unwrap_or(control.place);
        let place = Rect::new(moved(corner, place.origin), place.size);
        let hovered = self.pointed.is_some_and(|at| control.place.contains(at));
        if let Some(words) = &control.words {
            let down = (place.height() - words.size().height) / 2.0;
            let aside = (place.width() - words.size().width) / 2.0;
            let at = Point::new(place.left() + aside, place.top() + down);
            // How many lines are left out is said in every heading, so it is as
            // quiet as the heading's words until the pointer is over it.
            let quiet = shown.heading.is_some() && matches!(control.does, Does::Open(..));
            let ink = match (hovered, quiet && !cx.high_contrast()) {
                (true, _) => cx.color(Token::LinkHover),
                (false, true) => readable(cx.color(Token::Muted), cx.color(Token::Sunken)),
                (false, false) => cx.color(Token::Link),
            };
            painter.opacity(if control.state.available { 1.0 } else { DIMMED }, |painter| {
                words.paint(painter, at, ink, Antialias::Gray);
            });
        } else if let (RowKind::Heading(part), Some(ticks)) = (shown.row.kind, &self.kind.ticks)
            && let Some(part) = self.part(part)
        {
            let state = ticks.lines.of_part(&self.kind.versions, part);
            self.paint_tick_box(cx, painter, place, state, hovered);
        }
        if self.keyboard_in_text() && self.cursor.row == shown.at && self.cursor.control == number {
            let around = if control.words.is_some() { place.inset(3.0) } else { place.inset(-3.0) };
            let ring = RoundedRect::new(around, 3.0);
            painter.stroke(&ring, cx.color(Token::Focus), &StrokeStyle::new(2.0));
        }
    }

    /// A box, of a line or of a part.
    pub(super) fn paint_tick_box(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        place: Rect,
        state: TickState,
        hovered: bool,
    ) {
        let touch = Touch { hovered, pressed: false };
        let available = self.can_tick.available;
        painter.opacity(if available { 1.0 } else { DIMMED }, |painter| {
            paint_box(cx, painter, place, state, touch, available);
        });
    }
}
