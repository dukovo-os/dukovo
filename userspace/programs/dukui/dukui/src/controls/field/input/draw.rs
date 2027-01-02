// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Drawing a text and telling the screen reader of it: the blocks in
//! view with their highlights and the caret, and the lines the reader is
//! given with the places in them.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_text::edit::{Block, Source, word_starts};

use super::super::super::look::underline;
use super::{CARET, Input};
use crate::access::{self, TextRun};
use crate::render::Painter;
use crate::style::Token;
use crate::widget::{AccessCx, PaintCx};

/// What a control draws on its text besides the text itself, asked for each
/// block in view with the block's top left in the window.
pub(in super::super) trait Dress {
    /// The byte ranges of the source in the block that have a color of
    /// their own, in the order of the text and apart.
    fn colors(&self, _block: &Block) -> Vec<(Range<usize>, Color)> {
        Vec::new()
    }

    /// The color of the selection, when it is not the usual one.
    fn selection(&self) -> Option<Color> {
        None
    }

    /// Draws what is behind the selection.
    fn behind(&self, _painter: &mut Painter<'_>, _block: &Block, _corner: Point) {}

    /// Draws what is over the text.
    fn over(&self, _painter: &mut Painter<'_>, _block: &Block, _corner: Point) {}
}

/// A text with nothing else drawn on it.
pub(in super::super) struct Plain;

impl Dress for Plain {}

/// Gives `range` the color `color` in `colors`, ranges in order and apart.
pub(in crate::controls) fn cover(
    colors: &mut Vec<(Range<usize>, Color)>,
    range: Range<usize>,
    color: Color,
) {
    if range.is_empty() {
        return;
    }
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

impl Input {
    /// Draws the highlights, the text and its composition, and the caret
    /// when `focused`, clipped to the text's box, with what `dress` draws on
    /// it. `bounds` is where the control is in the window.
    pub(in super::super) fn paint(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        bounds: Rect,
        ink: Color,
        dress: &dyn Dress,
        focused: bool,
    ) {
        let origin = self.text_origin();
        let at = |point: Point| Point::new(bounds.left() + point.x, bounds.top() + point.y);
        let corner = |place: Point| at(Point::new(origin.x + place.x, origin.y + place.y));
        let shown = Rect::new(at(self.view.origin), self.view.size);
        painter.clip(&shown, |painter| {
            for block in self.seen() {
                dress.behind(painter, block, corner(block.at));
            }
            let selection = dress.selection().unwrap_or_else(|| cx.color_named("selection"));
            for rect in &self.highlights {
                painter.fill(&Rect::new(corner(rect.origin), rect.size), selection);
            }
            // The selection's own color in high contrast is as light as the ink.
            let inverts = cx.high_contrast() && dress.selection().is_none();
            for block in self.seen() {
                let corner = corner(block.at);
                let local = |range: Range<usize>| block.local(range.start)..block.local(range.end);
                let mut colors: Vec<(Range<usize>, Color)> = dress
                    .colors(block)
                    .into_iter()
                    .map(|(range, color)| (local(range), color))
                    .collect();
                if inverts {
                    self.cover_selected(&mut colors, block, cx.color(Token::OnAccent));
                }
                if colors.is_empty() {
                    block.laid.paint(painter, corner, ink, Antialias::Gray);
                } else {
                    block.laid.paint_parts(painter, corner, ink, &colors, Antialias::Gray);
                }
                if let Some(composed) = block.composed() {
                    underline(painter, &block.laid, corner, composed, ink);
                }
                dress.over(painter, block, corner);
            }
            if focused {
                let caret = self.caret_in_control();
                let mut line = Rect::new(caret.origin, Size::new(CARET, caret.size.height));
                let mut ink = ink;
                if inverts && self.is_highlighted(line.center()) {
                    // As the letters there, and a little in, so that the
                    // selection shows at both its sides.
                    ink = cx.color(Token::OnAccent);
                    line.origin.x += CARET;
                }
                painter.fill(&Rect::new(at(line.origin), line.size), ink);
            }
        });
    }

    /// Whether the selection shows at `point` of the control.
    fn is_highlighted(&self, point: Point) -> bool {
        let origin = self.text_origin();
        let point = Point::new(point.x - origin.x, point.y - origin.y);
        self.highlights.iter().any(|rect| rect.contains(point))
    }

    /// Gives the selected letters of `block` in `colors` the color `ink`, but
    /// for those that a dress hides.
    fn cover_selected(&self, colors: &mut Vec<(Range<usize>, Color)>, block: &Block, ink: Color) {
        let hidden: Vec<_> =
            colors.iter().filter(|(_, color)| color.alpha() <= 0.0).cloned().collect();
        for selection in self.editing.selections() {
            let selected = selection.range();
            let range = block.local(selected.start)..block.local(selected.end);
            cover(colors, range, ink);
        }
        for (range, color) in hidden {
            cover(colors, range, color);
        }
    }

    /// The blocks in view, of those laid out for the reader a screen past
    /// it.
    pub(in super::super) fn seen(&self) -> impl Iterator<Item = &Block> {
        let down = self.scroll.y..self.scroll.y + self.view.height();
        self.band
            .iter()
            .map(|(block, _)| block)
            .filter(move |block| block.bottom() >= down.start && block.at.y <= down.end)
    }

    /// Writes the lines of the paragraphs laid out, in view and a screen
    /// above and below, and the selection in them, on `node`. Each
    /// paragraph's last line holds the line break after it, as the reader
    /// reads a hard line's end, so an empty paragraph is a line of its own;
    /// its words are those the person's Ctrl+arrows stop at.
    pub(in super::super) fn describe(
        &self,
        cx: &AccessCx,
        node: &mut access::Node,
        source: &dyn Source,
    ) {
        let bounds = cx.bounds();
        let origin = self.text_origin();
        let mut words = self.words.borrow_mut();
        let known = std::mem::take(&mut *words);
        for (block, gap) in &self.band {
            let laid = &block.laid;
            let corner = Point::new(
                bounds.left() + origin.x + block.at.x,
                bounds.top() + origin.y + block.at.y,
            );
            // The reader reads what the text has, where it is laid out with
            // other letters.
            let own = (self.code.is_some() && block.composed().is_none())
                .then(|| source.slice(block.range.clone()));
            let text = own.as_deref().unwrap_or(laid.text());
            // Text laid out with other letters may have other words.
            let as_laid = text == laid.text();
            let found = known.iter().find(|(one, _)| as_laid && Arc::ptr_eq(one, laid));
            let starts =
                found.map_or_else(|| word_starts(text).into(), |(_, starts)| Rc::clone(starts));
            let mut runs = TextRun::lines_with_words(text, laid, corner, &starts);
            if as_laid {
                words.push((Arc::clone(laid), starts));
            }
            if *gap > 0
                && let Some(last) = runs.last_mut()
            {
                last.text.push_str(&source.slice(block.range.end..block.range.end + gap));
                last.character_ends.push(last.text.len());
            }
            for run in runs {
                node.add_text_run(run);
            }
        }
        let selection = self.editing.selections()[0];
        node.set_text_selection(
            self.reader_offset(selection.anchor),
            self.reader_offset(selection.head),
        );
    }

    /// Where `offset` of the source is in the text the reader is given,
    /// which holds the composition, after which the cursor stands. An
    /// offset in a line the reader is not given is at the end of the one
    /// before.
    fn reader_offset(&self, offset: usize) -> usize {
        let mut read = 0;
        let mut place = 0;
        for (block, gap) in &self.band {
            if offset < block.range.start {
                break;
            }
            let local = offset.min(block.range.end) - block.range.start;
            place = read
                + match block.composed() {
                    Some(composed) if local >= composed.start => local + composed.len(),
                    _ => local,
                };
            read += block.laid.text().len() + gap;
        }
        place
    }

    /// The offset of the source that is `read` bytes into the text the
    /// reader is given: the inverse of `reader_offset`, a byte of the
    /// composition being the cursor's.
    pub(super) fn source_offset(&self, source: &dyn Source, read: usize) -> usize {
        let mut left = read;
        for (block, gap) in &self.band {
            let len = block.laid.text().len();
            if left < len + gap {
                // A byte in the line break is at the paragraph's end.
                return block.source(left).min(source.len());
            }
            left -= len + gap;
        }
        self.band.last().map_or(0, |(block, _)| block.range.end).min(source.len())
    }
}
