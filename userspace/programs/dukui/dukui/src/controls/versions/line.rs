// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Draws a line of a text that is compared with another: the grounds of the
//! words that changed in it, what is selected, and its letters in the colors of
//! its code. Two versions of a text and the two sides of a merge both show
//! their lines so.

use std::ops::Range;

use dukui_render::color::Color;
use dukui_render::geometry::{Path, Point, Rect, RoundedRect};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::edit::Block;

use super::texts::LaidLine;
use crate::controls::field::find_bar::{ink_of_find, mark_find};
use crate::controls::field::{Decorations, cover, hidden_in, paint_mark};
use crate::controls::look::readable;
use crate::render::Painter;
use crate::style::Token;
use crate::versions::SideText;
use crate::widget::PaintCx;

/// How far apart the lines of the hatching are, across.
const HATCH: f64 = 8.0;

/// The corner of the ground of a changed word.
const WORD_RADIUS: f64 = 2.0;

/// A line to draw, on its ground.
pub(in crate::controls) struct Line<'a> {
    pub(in crate::controls) text: &'a SideText,
    pub(in crate::controls) line: usize,
    pub(in crate::controls) laid: &'a LaidLine,
    pub(in crate::controls) colors: Option<&'a Decorations>,
    /// The words that changed, in bytes from the line's start.
    pub(in crate::controls) words: &'a [Range<usize>],
    pub(in crate::controls) ground: Color,
    pub(in crate::controls) words_ground: Color,
    /// The bytes of the text that are selected.
    pub(in crate::controls) selected: Range<usize>,
    /// The bytes of the text that a search found.
    pub(in crate::controls) finds: &'a [Range<usize>],
    /// Whether what is selected is the one of them that the person is at.
    pub(in crate::controls) at_find: bool,
}

impl Line<'_> {
    /// Draws the line with its top left corner at `from`.
    pub(in crate::controls) fn paint(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        from: Point,
    ) {
        let start = self.text.start(self.line);
        let bright = cx.high_contrast();
        for block in &self.laid.blocks {
            let at = Point::new(from.x + block.at.x, from.y + block.at.y);
            let places = |range: Range<usize>| {
                block.rects(range).into_iter().map(move |rect| {
                    Rect::new(Point::new(from.x + rect.left(), from.y + rect.top()), rect.size)
                })
            };
            let colors = self.colors.filter(|colors| colors.revision() == self.text.revision());
            let colors = colors.map_or_default(|colors| colors.colors_in(&block.range));
            let mut inks: Vec<(Range<usize>, Color)> = (colors.into_iter())
                .map(|(range, token)| (range, readable(cx.color(token), self.ground)))
                .collect();
            for word in self.words {
                let word = start + word.start..start + word.end;
                let word = within(&word, &block.range);
                for place in places(word.clone()) {
                    painter.fill(&RoundedRect::new(place, WORD_RADIUS), self.words_ground);
                }
                let ink = cx.color(if bright { Token::OnAccent } else { Token::Text });
                cover(&mut inks, word, ink);
            }
            for find in self.finds {
                places(within(find, &block.range)).for_each(|place| mark_find(cx, painter, place));
            }
            for place in places(self.selected.clone()) {
                painter.fill(&place, chosen_ground(cx, self.at_find));
            }
            if bright || self.at_find {
                let ink = if self.at_find { ink_of_find(cx) } else { cx.color(Token::OnAccent) };
                cover(&mut inks, within(&self.selected, &block.range), ink);
            }
            let hidden = hidden_of(self.text.line(self.line), start, block);
            for (range, _) in &hidden {
                cover(&mut inks, range.clone(), Color::rgb8(0, 0, 0).with_alpha(0.0));
            }
            for (range, _) in &mut inks {
                *range = block.local(range.start)..block.local(range.end);
            }
            let ink = cx.color(Token::Text);
            block.laid.paint_parts(painter, at, ink, &inks, Antialias::Gray);
            for (range, character) in hidden {
                places(range).for_each(|place| paint_mark(cx, painter, character, place));
            }
        }
    }
}

/// The ground of what is selected, which is brighter for a match of a search.
pub(super) fn chosen_ground(cx: &PaintCx<'_>, at_find: bool) -> Color {
    if at_find { cx.color(Token::Highlight) } else { cx.color_named("selection") }
}

/// What of `range` is in `all`; nothing at its edge for one beside it.
pub(super) fn within(range: &Range<usize>, all: &Range<usize>) -> Range<usize> {
    range.start.clamp(all.start, all.end)..range.end.clamp(all.start, all.end)
}

/// The characters of `block` that do not show, as bytes of the side's text.
fn hidden_of(line: &str, start: usize, block: &Block) -> Vec<(Range<usize>, char)> {
    let part = block.range.start - start..block.range.end - start;
    hidden_in(&line[part])
        .map(|(at, one, _)| {
            let from = block.range.start + at;
            (from..from + one.len_utf8(), one)
        })
        .collect()
}

/// Hatches `place`, where a side has no line.
pub(in crate::controls) fn hatch(cx: &PaintCx<'_>, painter: &mut Painter<'_>, place: Rect) {
    let mut lines = Path::new();
    // The lines hold still while the rows scroll and go on from row to row.
    let mut foot = place.left() - place.height();
    while foot < place.right() {
        lines.move_to(Point::new(foot, place.bottom()));
        lines.line_to(Point::new(foot + place.height(), place.top()));
        foot += HATCH;
    }
    painter.clip(&place, |painter| {
        painter.stroke(&lines, cx.color_named("version.gap"), &StrokeStyle::new(1.0));
    });
}
