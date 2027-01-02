// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Draws the sides: each head under an edge in its side's color, and the rows
//! in view. A line that its side changed has the side's ground and its sign, a
//! square that is filled at the left for the one side and at the right for the
//! other, so no side is told by its color alone.

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::TextStyle;

use super::lanes::Lane;
use super::rows::Row;
use super::{Cell, EDGE, HEAD_PAD, SIGN, ShownRow, SidesWidget, version};
use crate::controls::look::{DIMMED, Touch, readable};
use crate::controls::merging::sign::{paint_sign, side_color};
use crate::controls::toggle::paint_box;
use crate::controls::versions::line::{Line, hatch};
use crate::controls::versions::texts::style;
use crate::layout::paint_thumb;
use crate::merging::{Kind, Origin, Side};
use crate::render::Painter;
use crate::style::Token;
use crate::widget::PaintCx;
use crate::window_tree::env::Direction;

impl SidesWidget {
    pub(super) fn draw(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let corner = bounds.origin;
        painter.fill(&bounds, cx.color(Token::Background));
        self.paint_heads(cx, painter, corner);
        cx.paint_children(painter);
        let view = place(corner, self.view);
        painter.clip(&view, |painter| {
            self.paint_grounds(cx, painter, corner);
            self.paint_picked(cx, painter, corner);
            for shown in &self.shown {
                self.paint_gutter(cx, painter, corner, shown);
            }
            for (at, lane) in self.lanes.iter().enumerate() {
                for shown in &self.shown {
                    for cell in shown.cells.iter().filter(|cell| cell.lane == at) {
                        // The text from before goes over both lanes.
                        let right =
                            if cell.side == Side::Base { self.view.right() } else { lane.right };
                        let text = Rect::new(
                            Point::new(corner.x + lane.text, corner.y + shown.top),
                            Size::new(right - lane.text, self.line_height()),
                        );
                        painter.clip(&text, |painter| self.paint_text(cx, painter, text, cell));
                    }
                }
            }
            self.paint_here(cx, painter, corner);
        });
        for down in [true, false] {
            if let Some((bar, around)) = self.bar(down) {
                // Code reads from the left in every language, and its bars
                // with it.
                let way = Direction::LeftToRight;
                let track = bar.track(place(corner, around), way);
                painter.fill(&track, cx.color(Token::Sunken));
                paint_thumb(cx, painter, bar.thumb_rect(track, way), down);
            }
        }
        self.paint_ruler(cx, painter, corner);
    }

    fn paint_heads(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, corner: Point) {
        // One ground for all of the strip, over the bar and the ruler too, with a
        // line between the two heads.
        let strip = Size::new(self.size.width, self.view.top());
        painter.fill(&Rect::new(corner, strip), cx.color(Token::Pane));
        let middle = Point::new(corner.x + self.heads[0].right(), corner.y);
        painter.fill(&Rect::new(middle, Size::new(1.0, strip.height)), cx.color(Token::Border));
        let under = Point::new(corner.x, corner.y + strip.height - 1.0);
        painter.fill(&Rect::new(under, Size::new(strip.width, 1.0)), cx.color(Token::Border));
        for (head, of) in self.heads.iter().zip([Side::One, Side::Other]) {
            let head = place(corner, *head);
            let edge = Rect::new(head.origin, Size::new(head.width(), EDGE));
            painter.fill(&edge, side_color(cx, of, "edge"));
            let left = match cx.direction() {
                Direction::LeftToRight => head.left() + HEAD_PAD,
                Direction::RightToLeft => head.right() - HEAD_PAD - SIGN,
            };
            let sign = Point::new(left, head.top() + EDGE + HEAD_PAD + 4.0);
            let sign = Rect::new(sign, Size::new(SIGN, SIGN));
            paint_sign(cx, painter, sign, origin(of), cx.color(Token::Pane));
        }
    }

    /// The ground of each line, the line between two lanes, and the hatching
    /// where a side has no line.
    fn paint_grounds(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, corner: Point) {
        let line = self.line_height();
        // Rows without a line that follow one another are hatched as one.
        let mut gaps: [Option<Rect>; 2] = [None; 2];
        for shown in &self.shown {
            let across = |lane: &Lane| {
                let at = Point::new(corner.x + lane.left, corner.y + shown.top);
                Rect::new(at, Size::new(lane.right - lane.left, line))
            };
            if let Row::Name { .. } | Row::Before { .. } = shown.row {
                let at = Point::new(corner.x, corner.y + shown.top);
                let all = Rect::new(at, Size::new(self.view.width(), line));
                painter.fill(&all, cx.color(Token::Sunken));
            }
            for (at, lane) in self.lanes.iter().enumerate() {
                if let Some(cell) = shown.cells.iter().find(|cell| cell.lane == at) {
                    if cell.changed && cell.side != Side::Base {
                        painter.fill(&across(lane), side_color(cx, cell.side, ""));
                    }
                } else if let Row::Lines { .. } = shown.row {
                    let place = across(lane);
                    match &mut gaps[at] {
                        Some(gap) if gap.bottom() >= place.top() - 0.5 => {
                            gap.size.height = place.bottom() - gap.top();
                        }
                        gap => {
                            if let Some(gap) = gap.replace(place) {
                                hatch(cx, painter, gap);
                            }
                        }
                    }
                }
            }
        }
        for gap in gaps.into_iter().flatten() {
            hatch(cx, painter, gap);
        }
        if let [_, other] = &self.lanes[..] {
            for shown in self.shown.iter().filter(|shown| matches!(shown.row, Row::Lines { .. })) {
                let at = Point::new(corner.x + other.left - 1.0, corner.y + shown.top);
                painter.fill(&Rect::new(at, Size::new(1.0, line)), cx.color(Token::Border));
            }
        }
    }

    /// The lines that are picked, under their text.
    fn paint_picked(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, corner: Point) {
        let picked = self.cursor.picked();
        if picked.len() < 2 {
            return;
        }
        for shown in self.shown.iter().filter(|shown| picked.contains(&shown.at)) {
            for cell in shown.cells.iter().filter(|cell| cell.side == self.cursor.side) {
                let lane = &self.lanes[cell.lane];
                let at = Point::new(corner.x + lane.numbers - 4.0, corner.y + shown.top);
                let size = Size::new(lane.sign - lane.numbers, self.line_height());
                painter.fill(&Rect::new(at, size), cx.color_named("selection"));
            }
        }
    }

    /// What stands before the text of a line, or the words of a row that stands
    /// over others.
    fn paint_gutter(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        corner: Point,
        shown: &ShownRow,
    ) {
        let line = self.line_height();
        if let Row::Name { of, .. } = shown.row {
            let lane = &self.lanes[0];
            let middle = corner.y + shown.top + line / 2.0;
            let mut left = corner.x + lane.numbers;
            if of != Side::Base {
                let at = Point::new(left, (middle - SIGN / 2.0).round());
                let sign = Rect::new(at, Size::new(SIGN, SIGN));
                paint_sign(cx, painter, sign, origin(of), cx.color(Token::Sunken));
                left += SIGN + 6.0;
            }
            let ink = readable(cx.color(Token::Muted), cx.color(Token::Sunken));
            if let Some(words) = &shown.words {
                let at = Point::new(left, middle - words.size().height / 2.0);
                words.paint(painter, at, ink, Antialias::Gray);
            }
            return;
        }
        let numbered = self.cursor.picked();
        for cell in &shown.cells {
            let lane = &self.lanes[cell.lane];
            let on = SidesWidget::ground(cx, cell);
            let is_picked =
                numbered.len() > 1 && numbered.contains(&shown.at) && cell.side == self.cursor.side;
            let ink = match (is_picked, cx.high_contrast()) {
                (true, true) => cx.color(Token::OnAccent),
                (true, false) => cx.color(Token::Text),
                _ => readable(cx.color(Token::Muted), on),
            };
            let number = cx.layout_text(&(cell.line + 1).to_string(), &style(), None);
            let down = self.texts[0].line_baseline() - number.baseline();
            let at = Point::new(
                corner.x + lane.numbers_end - number.width(),
                corner.y + shown.top + down,
            );
            number.paint(painter, at, ink);
            if cell.side == Side::Base {
                continue;
            }
            if cell.changed {
                let middle = corner.y + shown.top + line / 2.0;
                let at = Point::new(corner.x + lane.sign, (middle - SIGN / 2.0).round());
                let sign = Rect::new(at, Size::new(SIGN, SIGN));
                paint_sign(cx, painter, sign, origin(cell.side), on);
            }
            if let Kind::Place(_) = self.draft().regions()[shown.row.region()].kind {
                self.paint_line_box(cx, painter, corner, shown, cell);
            }
        }
    }

    /// The box of a line, with its place in the order where that is not the
    /// order of the sides.
    fn paint_line_box(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        corner: Point,
        shown: &ShownRow,
        cell: &Cell,
    ) {
        let lane = &self.lanes[cell.lane];
        let around = place(corner, lane.box_at(shown.top, self.line_height()));
        let tick = self.tick_of(shown.row.region(), cell.side, cell.line);
        let ticked = self.ticking(shown.at, cell.side).unwrap_or(tick.is_some());
        let hovered =
            self.pointed.is_some_and(|at| lane.box_at(shown.top, self.line_height()).contains(at));
        let touch = Touch { hovered, pressed: false };
        let available = self.can.available;
        painter.opacity(if available { 1.0 } else { DIMMED }, |painter| {
            let Some(Some(number)) = tick.filter(|_| ticked) else {
                paint_box(cx, painter, around, ticked.into(), touch, available);
                return;
            };
            painter.fill(&RoundedRect::new(around, 3.0), cx.color(Token::Accent));
            let number = cx.layout_text(&number.to_string(), &TextStyle::caption(), None);
            let at = Point::new(
                around.left() + (around.width() - number.width()) / 2.0,
                around.top() + (around.height() - number.height()) / 2.0,
            );
            number.paint(painter, at, cx.color(Token::OnAccent));
        });
    }

    fn ground(cx: &PaintCx<'_>, cell: &Cell) -> Color {
        match cell.side {
            Side::Base => cx.color(Token::Sunken),
            side if cell.changed => side_color(cx, side, ""),
            _ => cx.color(Token::Background),
        }
    }

    fn paint_text(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, text: Rect, cell: &Cell) {
        let (of, version) = version(cell.side);
        let colors = match cell.side {
            Side::Base => None,
            side => self.kind.colors[super::index(side)].as_ref(),
        };
        let line = Line {
            text: self.draft().changed(of).text(version),
            line: cell.line,
            laid: &cell.laid,
            colors,
            words: &cell.words,
            ground: SidesWidget::ground(cx, cell),
            words_ground: side_color(cx, of, "words"),
            selected: 0..0,
            finds: &[],
            at_find: false,
        };
        line.paint(cx, painter, Point::new(text.left() - self.across, text.top()));
    }

    /// A frame around the region that the person is at, and a ring around the
    /// line that the keyboard is at.
    fn paint_here(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, corner: Point) {
        let line = self.line_height();
        let top_of = |row: usize| corner.y + self.view.top() + row as f64 * line - self.scroll;
        if let Some((_, rows)) = self.here() {
            let (top, bottom) = (top_of(rows.start), top_of(rows.end));
            let color = cx.color(Token::Accent);
            let bar = Rect::new(Point::new(corner.x, top), Size::new(3.0, bottom - top));
            painter.fill(&bar, color);
            for at in [top - 1.0, bottom] {
                let over = Point::new(corner.x, at.round());
                painter.fill(&Rect::new(over, Size::new(self.view.width(), 1.0)), color);
            }
        }
        if !self.focused || self.rows.len() == 0 {
            return;
        }
        let at = self.cursor.row;
        let lane = self.lane_of(self.cursor.side);
        let place = Rect::new(
            Point::new(corner.x + lane.left + 4.0, top_of(at)),
            Size::new(lane.right - lane.left - 5.0, line),
        );
        let ring = RoundedRect::new(place.inset(0.75), 3.0);
        painter.stroke(&ring, cx.color(Token::Focus), &StrokeStyle::new(1.5));
    }

    /// The lane that a side is in.
    pub(super) fn lane_of(&self, side: Side) -> &Lane {
        &self.lanes[super::index(side).min(self.lanes.len() - 1)]
    }
}

/// A side as who a line is from.
fn origin(side: Side) -> Origin {
    if side == Side::Other { Origin::Other } else { Origin::One }
}

/// `place`, a part of the widget, in the window.
fn place(corner: Point, place: Rect) -> Rect {
    Rect::new(Point::new(corner.x + place.left(), corner.y + place.top()), place.size)
}
