// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an editor draws on its text: the colors, the grounds, the boxes
//! and the wavy lines of its decorations and diagnostics, each in the
//! theme's color. A block asks for its own alone, by a binary search, so a
//! frame costs what is in view.

use std::ops::Range;

use dukui_render::color::Color;
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::edit::Block;

use super::super::input::Dress;
use super::decorations::{Look, Severity};
use super::marks::flat;
use super::widget::EditorWidget;
use crate::render::Painter;
use crate::style::{Scheme, Token};
use crate::widget::PaintCx;

/// How far apart the crests of a wavy line are, and how far it goes up and
/// down.
const CREST: f64 = 4.0;
const RISE: f64 = 1.25;

/// The corner of a box around letters.
const BOX_RADIUS: f64 = 2.0;

/// How much of its color the ground of a match has.
const FOUND: f32 = 0.3;

/// How wide the sign that lines are folded is, and how far from the text.
const FOLD_SIGN: f64 = 20.0;
const BESIDE: f64 = 6.0;

/// The text of an editor as it is dressed for one frame.
pub(super) struct Dressed<'a, 'c> {
    pub(super) cx: &'a PaintCx<'c>,
    pub(super) widget: &'a EditorWidget,
}

impl Dressed<'_, '_> {
    /// The decorations that touch `block`, each with its bytes in it.
    fn looks<T>(&self, block: &Block, of: impl Fn(&Look) -> Option<T>) -> Vec<(Range<usize>, T)> {
        let range = &block.range;
        let marks = self.widget.marks.decorations.touching(range);
        marks
            .into_iter()
            .filter_map(|mark| {
                let part = mark.range.start.max(range.start)..mark.range.end.min(range.end);
                of(&mark.what).filter(|_| !part.is_empty()).map(|what| (part, what))
            })
            .collect()
    }

    /// The part of the match the person is at that is in `block`.
    fn current(&self, block: &Block) -> Option<Range<usize>> {
        let at = self.widget.current_find()?;
        let find = self.widget.finds().get(at)?;
        let part = find.start.max(block.range.start)..find.end.min(block.range.end);
        (part.start < part.end).then_some(part)
    }

    /// The places of the bytes `range` of `block`, whose corner is `corner`.
    pub(super) fn places(
        block: &Block,
        corner: Point,
        range: Range<usize>,
    ) -> impl Iterator<Item = Rect> {
        let local = block.local(range.start)..block.local(range.end);
        block.laid.range_rects(local).into_iter().map(move |rect| {
            Rect::new(Point::new(corner.x + rect.left(), corner.y + rect.top()), rect.size)
        })
    }

    /// Draws a wavy line in the color of `severity` under the bytes `range`
    /// of `block`.
    fn wave(
        &self,
        painter: &mut Painter<'_>,
        block: &Block,
        corner: Point,
        range: Range<usize>,
        severity: Severity,
    ) {
        let color = self.cx.color(severity.color());
        let local = block.local(range.start)..block.local(range.end);
        for line in block.laid.underlines(local) {
            let from = Point::new(corner.x + line.left(), corner.y + line.top() + 0.5);
            let shape = if self.cx.high_contrast() { severity } else { Severity::Mistake };
            under(painter, from, line.width(), shape, color);
        }
    }
}

/// Gives `range` the color `color` in `colors`, ranges in order and apart.
fn cover(colors: &mut Vec<(Range<usize>, Color)>, range: Range<usize>, color: Color) {
    let first = colors.partition_point(|(one, _)| one.end <= range.start);
    let after = colors.partition_point(|(one, _)| one.start < range.end);
    let mut parts = Vec::with_capacity(3);
    if let Some((one, own)) = colors[first..after].first()
        && one.start < range.start
    {
        parts.push((one.start..range.start, *own));
    }
    parts.push((range.clone(), color));
    if let Some((one, own)) = colors[first..after].last()
        && one.end > range.end
    {
        parts.push((range.end..one.end, *own));
    }
    colors.splice(first..after, parts);
}

impl Dress for Dressed<'_, '_> {
    fn colors(&self, block: &Block) -> Vec<(Range<usize>, Color)> {
        let looks = self.looks(block, |look| look.color.map(|token| self.cx.color(token)));
        let mut colors = flat(looks);
        if let Some(find) = self.current(block) {
            // The match the person is at has a ground of its own, which its
            // letters are read on.
            // The highlight is light where the text on accents is dark.
            let light = self.cx.scheme() == Scheme::Light;
            let ink = if light { Token::Text } else { Token::OnAccent };
            cover(&mut colors, find, self.cx.color(ink));
        }
        for (range, _) in self.hidden(block) {
            cover(&mut colors, range, Color::rgb8(0, 0, 0).with_alpha(0.0));
        }
        colors
    }

    fn selection(&self) -> Option<Color> {
        let at = self.widget.current_find().filter(|_| !self.widget.finds().is_empty());
        at.map(|_| self.cx.color(Token::Highlight))
    }

    fn behind(&self, painter: &mut Painter<'_>, block: &Block, corner: Point) {
        for (range, color) in
            self.looks(block, |look| look.ground.map(|token| self.cx.color(token)))
        {
            for place in Self::places(block, corner, range) {
                painter.fill(&place, color);
            }
        }
        let highlight = self.cx.color(Token::Highlight);
        for find in self.widget.finds_in(&block.range) {
            let part = find.start.max(block.range.start)..find.end.min(block.range.end);
            for place in Self::places(block, corner, part) {
                let shape = RoundedRect::new(place, BOX_RADIUS);
                if !self.cx.high_contrast() {
                    painter.fill(&shape, highlight.with_alpha(FOUND));
                }
                let edge = RoundedRect::new(place.inset(0.5), BOX_RADIUS);
                painter.stroke(&edge, highlight, &StrokeStyle::new(1.0));
            }
        }
    }

    fn over(&self, painter: &mut Painter<'_>, block: &Block, corner: Point) {
        for (range, ()) in self.looks(block, |look| look.boxed.then_some(())) {
            for place in Self::places(block, corner, range) {
                let line = RoundedRect::new(place.inset(0.5), BOX_RADIUS);
                painter.stroke(&line, self.cx.color(Token::Muted), &StrokeStyle::new(1.0));
            }
        }
        for (range, severity) in self.looks(block, |look| look.wave) {
            self.wave(painter, block, corner, range, severity);
        }
        self.paint_hidden(painter, block, corner);
        if let Some(place) = self.widget.fold_sign(block) {
            let place =
                Rect::new(Point::new(corner.x + place.left(), corner.y + place.top()), place.size);
            let line = RoundedRect::new(place.inset(0.5), BOX_RADIUS);
            painter.stroke(&line, self.cx.color(Token::Muted), &StrokeStyle::new(1.0));
            for dot in [-1.0, 0.0, 1.0] {
                let middle = place.left() + place.width() / 2.0 + dot * 4.0;
                let at = Point::new(middle - 1.0, place.top() + place.height() / 2.0 - 1.0);
                painter.fill(&Rect::new(at, Size::new(2.0, 2.0)), self.cx.color(Token::Muted));
            }
        }
        for at in self.widget.brackets.into_iter().flatten() {
            if block.range.contains(&at) {
                for place in Self::places(block, corner, at..at + 1) {
                    let line = RoundedRect::new(place.inset(0.5), BOX_RADIUS);
                    painter.stroke(&line, self.cx.color(Token::Focus), &StrokeStyle::new(1.0));
                }
            }
        }
        for mark in self.widget.marks.problems.touching(&block.range) {
            self.wave(painter, block, corner, mark.range.clone(), mark.what.severity);
        }
    }
}

impl EditorWidget {
    /// The place in `block`, after its last letter, of the sign that lines
    /// are folded under it.
    fn fold_sign(&self, block: &Block) -> Option<Rect> {
        if !block.ends_paragraph() || self.folded.is_empty() {
            return None;
        }
        let line = self.work.paragraph(block.range.start);
        self.folded.at_line(&line)?;
        let last = block.laid.lines().last()?;
        let size = Size::new(FOLD_SIGN, (last.height - 4.0).max(6.0));
        let text = block.laid.range_rects(last.range.clone());
        let after = text.iter().map(Rect::right).fold(0.0, f64::max);
        Some(Rect::new(Point::new(after + BESIDE, last.top + 2.0), size))
    }

    /// The line whose sign that lines are folded under it is at `point` of
    /// the control.
    pub(super) fn fold_sign_at(&self, point: Point) -> Option<Range<usize>> {
        let at = self.input.in_text(point)?;
        let mut on = self.input.seen().filter(|block| {
            let within = Point::new(at.x - block.at.x, at.y - block.at.y);
            self.fold_sign(block).is_some_and(|place| place.contains(within))
        });
        on.next().map(|block| self.work.paragraph(block.range.start))
    }
}

impl Severity {
    /// The color it is shown in.
    pub(super) fn color(self) -> Token {
        match self {
            Severity::Note => Token::Accent,
            Severity::Warning => Token::Warn,
            Severity::Mistake => Token::Bad,
        }
    }
}

/// Draws a line from `from`, `width` wide, in the shape of `severity`: a
/// wave for a mistake, dashes for a warning and dots for a note. An empty
/// range, as of a word that is missing, has a crest all the same.
fn under(painter: &mut Painter<'_>, from: Point, width: f64, severity: Severity, color: Color) {
    let end = from.x + width.max(CREST);
    match severity {
        Severity::Mistake => {
            let mut path = Path::new();
            path.move_to(Point::new(from.x, from.y + RISE));
            let mut x = from.x;
            let mut up = true;
            while x < end {
                x = (x + CREST / 2.0).min(end);
                path.line_to(Point::new(x, if up { from.y - RISE } else { from.y + RISE }));
                up = !up;
            }
            let style = StrokeStyle::new(1.0).cap(Cap::Round).join(Join::Round);
            painter.stroke(&path, color, &style);
        }
        Severity::Warning | Severity::Note => {
            let (mark, gap): (f64, f64) =
                if severity == Severity::Note { (2.0, 2.0) } else { (6.0, 3.0) };
            let mut x = from.x;
            while x < end {
                let size = Size::new(mark.min(end - x), 2.0);
                painter.fill(&Rect::new(Point::new(x, from.y - 1.0), size), color);
                x += mark + gap;
            }
        }
    }
}
