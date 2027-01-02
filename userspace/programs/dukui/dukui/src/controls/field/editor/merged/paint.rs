// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Draws what the result of a merge shows beside its text: the grounds of a
//! side's lines and words, the signs in the gutter, and the bars.

use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::edit::Block;

use super::super::drawing::Dressed;
use super::super::widget::EditorWidget;
use super::{Merged, PAD, SIGN, needs};
use crate::controls::look::{DIMMED, readable};
use crate::controls::merging::offers_change;
use crate::controls::merging::sign::{paint_sign, side_color};
use crate::merging::{Origin, Side};
use crate::render::Painter;
use crate::style::Token;
use crate::widget::PaintCx;

impl EditorWidget {
    /// Draws the ground of each line that is one side's, under the text.
    pub(in super::super) fn paint_line_grounds(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        outer: Rect,
    ) {
        let Some(merged) = self.merged() else { return };
        let left = self.gutter.width.max(self.edge());
        let wide = self.size.width - self.bar_room() - self.edge() - left;
        let view = self.input.view();
        let text = Rect::new(
            Point::new(outer.left() + left, outer.top() + view.top()),
            Size::new(wide, view.height()),
        );
        painter.clip(&text, |painter| {
            for line in self.input.lines_in_view() {
                let paragraph = self.work.paragraph(line.range.start);
                let side = match merged.draft.line_in(paragraph).origin {
                    Some(Origin::One) => Side::One,
                    Some(Origin::Other) => Side::Other,
                    _ => continue,
                };
                let at = Point::new(text.left(), outer.top() + line.top);
                let ground = Rect::new(at, Size::new(wide, line.height));
                painter.fill(&ground, side_color(cx, side, ""));
            }
        });
    }

    /// Draws the bars in view over the text.
    pub(in super::super) fn paint_merge_bars(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        outer: Rect,
    ) {
        let Some(merged) = self.merged() else { return };
        let view = self.input.view();
        let clip = Rect::new(
            Point::new(outer.left(), outer.top() + view.top()),
            Size::new(self.size.width, view.height()),
        );
        painter.clip(&clip, |painter| {
            for (region, bar) in self.bars_in_view() {
                let at = Point::new(outer.left() + bar.left(), outer.top() + bar.top());
                let bar = Rect::new(at, bar.size);
                self.paint_merge_bar(cx, painter, merged, region, bar);
            }
        });
    }

    fn paint_merge_bar(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        merged: &Merged,
        region: usize,
        bar: Rect,
    ) {
        let draft = &merged.draft;
        let here = draft.at() == Some(region);
        let ground = cx.color(if here { Token::Pane } else { Token::Sunken });
        painter.fill(&bar, ground);
        for y in [bar.top(), bar.bottom() - 1.0] {
            let line = Rect::new(Point::new(bar.left(), y), Size::new(bar.width(), 1.0));
            painter.fill(&line, cx.color(Token::Border));
        }
        if here {
            let edge = Rect::new(bar.origin, Size::new(3.0, bar.height()));
            painter.fill(&edge, cx.color(Token::Accent));
        }
        let change = offers_change(draft, region).then(|| self.change_at(bar));
        let strong = needs(draft, region) || here;
        let ink = cx.color(if strong { Token::Text } else { Token::Muted });
        let middle = bar.top() + bar.height() / 2.0;
        if let Some(words) = self.between.words.get(&region) {
            let left = self.words_in(draft, region, bar).left();
            let at = Point::new(left, middle - words.size().height / 2.0);
            words.paint(painter, at, readable(ink, ground), Antialias::Gray);
        }
        if let (Some(place), Some(change)) = (change, &self.between.change) {
            let pointed = self.between.pointed == Some(region);
            let link = cx.color(if pointed { Token::LinkHover } else { Token::Link });
            let at = Point::new(place.left() + PAD, middle - change.size().height / 2.0);
            painter.opacity(if self.shown.available { 1.0 } else { DIMMED }, |painter| {
                change.paint(painter, at, link, Antialias::Gray);
            });
        }
    }
}

impl Dressed<'_, '_> {
    /// The words of `block` that were not there before, with who they are from.
    pub(in super::super) fn origins(&self, block: &Block) -> Vec<(std::ops::Range<usize>, Origin)> {
        let Some(merged) = self.widget.merged() else { return Vec::new() };
        let line = self.widget.work.paragraph(block.range.start);
        let words = merged.draft.line_in(line.clone()).words.into_iter();
        words
            .map(|(word, origin)| {
                let word = line.start + word.start..line.start + word.end;
                let part = word.start.clamp(block.range.start, block.range.end)
                    ..word.end.clamp(block.range.start, block.range.end);
                (part, origin)
            })
            .filter(|(word, _)| !word.is_empty())
            .collect()
    }

    /// Draws the grounds of those words: what a side wrote in the side's color,
    /// and what the person typed in a box.
    pub(in super::super) fn paint_origins(
        &self,
        painter: &mut Painter<'_>,
        block: &Block,
        corner: Point,
    ) {
        for (word, origin) in self.origins(block) {
            for place in Self::places(block, corner, word) {
                let shape = RoundedRect::new(place, 2.0);
                match origin {
                    Origin::One => painter.fill(&shape, side_color(self.cx, Side::One, "words")),
                    Origin::Other => {
                        painter.fill(&shape, side_color(self.cx, Side::Other, "words"));
                    }
                    Origin::Both | Origin::Typed => {
                        let edge = RoundedRect::new(place.inset(0.5), 2.0);
                        let ink = self.cx.color(Token::Muted);
                        painter.stroke(&edge, ink, &StrokeStyle::new(1.0));
                    }
                }
            }
        }
    }
}

/// Draws who a line is from in the gutter of an editor.
pub(in super::super) fn paint_origin(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    at: Point,
    origin: Origin,
) {
    let place = Rect::new(Point::new(at.x, (at.y - SIGN / 2.0).round()), Size::new(SIGN, SIGN));
    paint_sign(cx, painter, place, origin, cx.color(Token::Pane));
}
