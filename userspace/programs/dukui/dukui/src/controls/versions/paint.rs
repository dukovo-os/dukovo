// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Draws the rows in view: the grounds of the lines and the hatching where a
//! side has none, then what stands before the text, and then the text of each
//! lane, which is cut at the lane's edges. `paint_bars` draws the headings and
//! the folds.
//!
//! A sign and never the color alone says what became of a line, and words that
//! changed have a ground that is told from the line's without its hue.

use std::ops::Range;

use dukui_render::color::Color;
use dukui_render::geometry::{Path, Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, Join, StrokeStyle};

use super::lanes::Lane;
use super::line::{Line, chosen_ground, hatch, within};
use super::page::{Cell, ShownRow, Tone};
use super::texts::style;
use super::widget::VersionsWidget;
use crate::controls::field::find_bar;
use crate::controls::look::readable;
use crate::layout::paint_thumb;
use crate::render::Painter;
use crate::style::Token;
use crate::versions::Side;
use crate::widget::PaintCx;
use crate::window_tree::env::Direction;

/// The width of the caret.
const CARET: f64 = 1.0;

/// How far a selection reaches past the end of a line that it goes on from.
const LINE_END: f64 = 6.0;

impl VersionsWidget {
    pub(super) fn draw(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let corner = bounds.origin;
        let view = Rect::new(moved(corner, self.view.origin), self.view.size);
        painter.fill(&bounds, cx.color(Token::Background));
        find_bar::paint(self, cx, painter, bounds, 0.0);
        painter.clip(&view, |painter| {
            self.paint_grounds(cx, painter, corner);
            // The notes come before the text, which their shadows then do
            // not dim.
            cx.paint_children(painter);
            for shown in &self.shown {
                if shown.row.has_text() {
                    self.paint_gutter(cx, painter, corner, shown);
                } else {
                    self.paint_bar_row(cx, painter, corner, shown);
                }
            }
            for (at, lane) in self.lanes.iter().enumerate() {
                let left = corner.x + lane.text;
                let size = Size::new(lane.text_width(), view.height());
                let text = Rect::new(Point::new(left, view.top()), size);
                painter.clip(&text, |painter| {
                    for shown in &self.shown {
                        for cell in shown.cells.iter().filter(|cell| cell.lane == at) {
                            self.paint_text(cx, painter, corner, shown, cell);
                        }
                    }
                    self.paint_caret(cx, painter, corner, at);
                });
            }
        });
        for down in [true, false] {
            if let Some((bar, place)) = self.bar(down) {
                // Code reads from the left in every language, and its bars
                // with it.
                let way = Direction::LeftToRight;
                let track = bar.track(Rect::new(moved(corner, place.origin), place.size), way);
                painter.fill(&track, cx.color(Token::Sunken));
                paint_thumb(cx, painter, bar.thumb_rect(track, way), down);
            }
        }
    }

    /// The ground of each line, the line between two lanes, and the hatching.
    fn paint_grounds(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, corner: Point) {
        // Rows without a line that follow one another are hatched as one.
        let mut gap: Option<(usize, Rect)> = None;
        for shown in &self.shown {
            for (at, lane) in self.lanes.iter().enumerate() {
                let place = lane_of(corner, shown, lane);
                if let Some(cell) = shown.cells.iter().find(|cell| cell.lane == at) {
                    if cell.tone != Tone::Same {
                        painter.fill(&place, ground(cx, cell.tone));
                    }
                } else if shown.row.has_text() {
                    match &mut gap {
                        Some((of, rect)) if *of == at && rect.bottom() >= place.top() - 0.5 => {
                            rect.size.height = place.bottom() - rect.top();
                        }
                        _ => {
                            if let Some((_, rect)) = gap.replace((at, place)) {
                                hatch(cx, painter, rect);
                            }
                        }
                    }
                }
            }
        }
        if let Some((_, rect)) = gap {
            hatch(cx, painter, rect);
        }
        if let [_, new] = &self.lanes[..] {
            let at = Point::new(corner.x + new.left - 1.0, corner.y + self.view.top());
            let line = Rect::new(at, Size::new(1.0, self.view.height()));
            painter.fill(&line, cx.color(Token::Border));
        }
    }

    /// What stands before the text of a line: its box, its numbers and its
    /// sign.
    fn paint_gutter(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        corner: Point,
        shown: &ShownRow,
    ) {
        let is_picked = self.is_picked(shown.at);
        for cell in &shown.cells {
            let lane = &self.lanes[cell.lane];
            let picked = is_picked && lane.side.is_none_or(|side| side == self.cursor.side);
            let on = ground(cx, cell.tone);
            if picked {
                let at = Point::new(corner.x + lane.numbers - 4.0, corner.y + shown.top);
                let size = Size::new(lane.sign - lane.numbers, shown.height);
                painter.fill(&Rect::new(at, size), cx.color_named("selection"));
            }
            let ink = match (picked, cx.high_contrast()) {
                (true, true) => cx.color(Token::OnAccent),
                (true, false) => cx.color(Token::Text),
                _ => readable(cx.color(Token::Muted), on),
            };
            for (side, end) in [(Side::Old, lane.old), (Side::New, lane.new)] {
                let (Some(end), Some(line)) = (end, shown.row.line(side)) else { continue };
                let number = (line + 1).to_string();
                self.paint_word(cx, painter, (corner.x + end, corner.y + shown.top), &number, ink);
            }
            self.paint_sign(cx, painter, corner, shown, cell);
            if cell.tone != Tone::Same && self.kind.ticks.is_some() {
                self.paint_line_box(cx, painter, corner, shown, cell);
            }
        }
    }

    /// Draws `word` so that it ends at `right`, on the first line of a row at
    /// `top`.
    fn paint_word(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        (right, top): (f64, f64),
        word: &str,
        ink: Color,
    ) {
        let laid = cx.layout_text(word, &style(), None);
        let down = self.texts.line_baseline() - laid.baseline();
        laid.paint(painter, Point::new(right - laid.width(), top + down), ink);
    }

    /// A plus or a minus, and for a line that was moved an arrow toward its
    /// other place.
    fn paint_sign(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        corner: Point,
        shown: &ShownRow,
        cell: &Cell,
    ) {
        let lane = &self.lanes[cell.lane];
        let token = match (cell.tone, cell.side) {
            (Tone::Same, _) => return,
            (Tone::Moved(_), _) => Token::Muted,
            (_, Side::Old) => Token::Bad,
            (_, Side::New) => Token::Ok,
        };
        let ink = readable(cx.color(token), ground(cx, cell.tone));
        let middle = corner.y + shown.top + (self.texts.line_height() / 2.0).floor() + 0.5;
        let center = Point::new(corner.x + lane.sign + self.digit / 2.0, middle);
        sign(painter, center, cell.side == Side::New, self.digit, ink);
        let Tone::Moved(there) = cell.tone else { return };
        // The place is in the other version; the lines around it tell which
        // way that is from here.
        let down = there > self.across_from(cell);
        let center = Point::new(corner.x + lane.sign + 1.5 * self.digit + 1.0, middle);
        arrow(painter, center, down, ink);
    }

    /// The line across from that of `cell` in the other version, by the
    /// nearest change above it.
    fn across_from(&self, cell: &Cell) -> usize {
        let changes = self.kind.versions.changes();
        let own = |change: &crate::versions::VersionChange| match cell.side {
            Side::Old => (change.old.start, change.new.start),
            Side::New => (change.new.start, change.old.start),
        };
        let after = changes.partition_point(|change| own(change).0 <= cell.line);
        after.checked_sub(1).map_or(cell.line, |at| own(&changes[at]).1)
    }

    fn paint_line_box(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        corner: Point,
        shown: &ShownRow,
        cell: &Cell,
    ) {
        let lane = &self.lanes[cell.lane];
        let Some(place) = lane.box_at(shown.top, self.texts.line_height()) else { return };
        let place = Rect::new(moved(corner, place.origin), place.size);
        let ticked = self.ticking(shown.at, cell.side).unwrap_or_else(|| {
            let ticks = self.kind.ticks.as_ref();
            ticks.is_some_and(|ticks| ticks.lines.contains(cell.side, cell.line))
        });
        let hovered = self.points_at_box(shown.at, cell.side);
        self.paint_tick_box(cx, painter, place, ticked.into(), hovered);
    }

    /// Whether the cursor or a drag is over row `row`.
    fn is_picked(&self, row: usize) -> bool {
        match self.drag.as_ref().and_then(super::pointer::Drag::rows) {
            Some(rows) => rows.contains(&row),
            None => self.keyboard_in_text() && self.cursor.picked().contains(&row),
        }
    }

    /// The text of a line, with what is behind it and over it.
    fn paint_text(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        corner: Point,
        shown: &ShownRow,
        cell: &Cell,
    ) {
        let lane = &self.lanes[cell.lane];
        let from = Point::new(corner.x + lane.text - self.across, corner.y + shown.top);
        let (selected, goes_on) = self.selected_in(shown, cell);
        let text = self.kind.versions.text(cell.side);
        let line = Line {
            text,
            line: cell.line,
            laid: &cell.laid,
            colors: self.kind.colors[cell.side as usize].as_ref(),
            words: &cell.words,
            ground: ground(cx, cell.tone),
            words_ground: words_ground(cx, cell.side),
            selected,
            finds: self.finds_in(cell.side, &text.range(cell.line)),
            at_find: self.is_at_find(),
        };
        line.paint(cx, painter, from);
        self.paint_line_end(cx, painter, from, cell, goes_on);
    }

    /// What is at the end of a line: the selection where it goes on below, and
    /// how the line ends where that is another way than in the other version.
    fn paint_line_end(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        from: Point,
        cell: &Cell,
        goes_on: bool,
    ) {
        let Some(last) = cell.laid.blocks.last().filter(|last| last.ends_paragraph()) else {
            return;
        };
        let Some(line) = last.laid.lines().last() else { return };
        let end = last.at.x + last.laid.size().width;
        let at = Point::new(from.x + end, from.y + last.at.y + line.top);
        if goes_on {
            // It begins on a whole pixel, so that no seam shows between them.
            let from = Point::new(at.x.floor(), at.y);
            let size = Size::new(LINE_END, line.height);
            painter.fill(&Rect::new(from, size), chosen_ground(cx, self.is_at_find()));
        }
        if let Some((_, words)) = &cell.end {
            let ink = readable(cx.color(Token::Muted), ground(cx, cell.tone));
            let down = self.texts.line_baseline() - words.first_baseline();
            let at = Point::new(at.x + 2.0 * LINE_END, at.y + down);
            words.paint(painter, at, ink, Antialias::Gray);
        }
    }

    /// The bytes of the line of `cell` that are selected, and whether the
    /// selection goes on past its end.
    fn selected_in(&self, shown: &ShownRow, cell: &Cell) -> (Range<usize>, bool) {
        let (chosen, side) = (self.cursor.selected(), self.cursor.side);
        let own = shown.cell(side).is_some_and(|it| std::ptr::eq(it, cell));
        let (Some(line), true) = (shown.row.line(side), own && !chosen.is_empty()) else {
            return (0..0, false);
        };
        let of = self.kind.versions.text(side).range(line);
        let goes_on = chosen.start <= of.end && chosen.end > of.end;
        let part = within(&chosen, &of);
        // Where spaces do not count, the line that stands for this one may be
        // shorter.
        let text = self.kind.versions.text(cell.side);
        let shows = text.range(cell.line);
        let there =
            |at: usize| shows.start + text.line(cell.line).floor_char_boundary(at - of.start);
        (there(part.start)..there(part.end), goes_on)
    }

    fn paint_caret(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, corner: Point, lane: usize) {
        let here = (self.lanes.len() - 1).min(self.cursor.side as usize) == lane;
        let Some(caret) = self.caret.filter(|_| self.keyboard_in_text() && here) else { return };
        let size = Size::new(CARET, caret.height());
        let line = Rect::new(moved(corner, caret.origin), size);
        painter.fill(&line, cx.color(Token::Text));
    }
}

/// `place`, a point of the widget, in the window.
pub(super) fn moved(corner: Point, place: Point) -> Point {
    Point::new(corner.x + place.x, corner.y + place.y)
}

/// Where a row is in a lane.
fn lane_of(corner: Point, shown: &ShownRow, lane: &Lane) -> Rect {
    let at = Point::new(corner.x + lane.left, corner.y + shown.top);
    Rect::new(at, Size::new(lane.right - lane.left, shown.height))
}

/// The ground of a line.
fn ground(cx: &PaintCx<'_>, tone: Tone) -> Color {
    match tone {
        Tone::Same => cx.color(Token::Background),
        Tone::Added => cx.color_named("version.added"),
        Tone::Removed => cx.color_named("version.removed"),
        Tone::Moved(_) => cx.color_named("version.moved"),
    }
}

/// The ground of the words that changed in a line.
fn words_ground(cx: &PaintCx<'_>, side: Side) -> Color {
    cx.color_named(match side {
        Side::Old => "version.removed-words",
        Side::New => "version.added-words",
    })
}

/// A minus around `center`, or a plus, `wide` as a letter is. Both are drawn,
/// so that they are as wide and as strong as each other in every font.
fn sign(painter: &mut Painter<'_>, center: Point, plus: bool, wide: f64, ink: Color) {
    let arm = (0.4 * wide).round();
    let mut path = Path::new();
    path.move_to(Point::new(center.x - arm, center.y));
    path.line_to(Point::new(center.x + arm, center.y));
    if plus {
        path.move_to(Point::new(center.x, center.y - arm));
        path.line_to(Point::new(center.x, center.y + arm));
    }
    painter.stroke(&path, ink, &StrokeStyle::new(1.2));
}

/// A small arrow up or down around `center`.
fn arrow(painter: &mut Painter<'_>, center: Point, down: bool, ink: Color) {
    let way = if down { 1.0 } else { -1.0 };
    let (tail, tip) = (center.y - 3.5 * way, center.y + 3.5 * way);
    let mut path = Path::new();
    path.move_to(Point::new(center.x, tail));
    path.line_to(Point::new(center.x, tip));
    path.move_to(Point::new(center.x - 2.5, tip - 2.5 * way));
    path.line_to(Point::new(center.x, tip));
    path.line_to(Point::new(center.x + 2.5, tip - 2.5 * way));
    let style = StrokeStyle::new(1.0).cap(Cap::Round).join(Join::Round);
    painter.stroke(&path, ink, &style);
}
