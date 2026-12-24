// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the fields share when they draw: the sunken box, the notes under
//! it (an error, the Caps Lock warning) and the room around the text.

use std::sync::Arc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, TextAlign, TextStyle};
use dukui_tokens::Token;

use super::super::look::{from_start, two_stops};
use crate::render::Painter;
use crate::widget::{LayoutCx, PaintCx};
use crate::window_tree::env::Direction;

/// Room between the box's edge and its text, across.
pub(super) const PAD_X: f64 = 6.0;

/// Room between the box's edge and its text, down, in a box of several
/// lines.
pub(super) const PAD_Y: f64 = 4.0;

/// The room above and below the text in the field that renames an item in
/// place, whose row it does not make taller by more.
pub(super) const DRAFT_PAD: f64 = 1.0;

/// How wide a field is when its parent gives it room to choose.
pub(super) const NATURAL_WIDTH: f64 = 240.0;

/// The lines of text a text area shows at least.
pub(super) const AREA_LINES: f64 = 3.0;

/// Room between the box and the notes under it.
const NOTE_GAP: f64 = 3.0;

/// Draws the sunken box of a field in `bounds`: darker at the top, as the
/// spec draws it, with the focus color around it while it has the focus
/// and the bad color while its value is refused.
pub(crate) fn paint_box(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    bounds: Rect,
    focused: bool,
    invalid: bool,
) {
    let radius = cx.token_size("corner.field");
    let outline = RoundedRect::new(bounds, radius);
    let (top, bottom) = (cx.color(Token::Sunken), cx.color(Token::Background));
    if cx.high_contrast() {
        painter.fill(&outline, cx.color(Token::Background));
    } else {
        painter.fill(&outline, two_stops(&bounds, top, bottom));
    }
    let border = match (invalid, focused) {
        (true, _) => cx.color(Token::Bad),
        (false, true) => cx.color(Token::Focus),
        (false, false) => cx.color_named("field.border"),
    };
    let line = 1.0 + f64::from(cx.high_contrast() || focused || invalid);
    let edge = RoundedRect::new(bounds.inset(line / 2.0), radius);
    painter.stroke(&edge, border, &StrokeStyle::new(line));
}

/// What a note under a field says, and what it is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum NoteKind {
    /// The value is refused.
    Error,
    /// A warning that the value may not be what the person means.
    Warning,
}

impl NoteKind {
    fn ink(self) -> Token {
        match self {
            NoteKind::Error => Token::Bad,
            NoteKind::Warning => Token::Muted,
        }
    }
}

/// The notes under a field, laid out for its width.
#[derive(Default)]
pub(super) struct Notes {
    lines: Vec<(Arc<Laid>, NoteKind)>,
}

impl Notes {
    /// Lays out `notes` in the width of a field.
    pub(super) fn lay_out(cx: &LayoutCx<'_>, notes: &[(String, NoteKind)], width: f64) -> Notes {
        let style = TextStyle::body();
        let lines = notes
            .iter()
            .map(|(words, kind)| (cx.line(words, &style, Some(width)), *kind))
            .collect();
        Notes { lines }
    }

    /// How tall the notes are with the gap above them; nothing without
    /// notes.
    pub(super) fn height(&self) -> f64 {
        if self.lines.is_empty() {
            return 0.0;
        }
        NOTE_GAP + self.lines.iter().map(|(laid, _)| laid.size().height).sum::<f64>()
    }

    /// Draws the notes from `top`, at the start edge of `bounds`.
    pub(super) fn paint(
        &self,
        cx: &PaintCx<'_>,
        painter: &mut Painter<'_>,
        bounds: Rect,
        top: f64,
    ) {
        let mut at = top + NOTE_GAP;
        for (laid, kind) in &self.lines {
            let size = laid.size();
            let left = from_start(bounds, cx.direction(), PAD_X, size.width);
            laid.paint(painter, Point::new(left, at), cx.color(kind.ink()), Antialias::Gray);
            at += size.height;
        }
    }
}

/// The color the text of a field is drawn in.
pub(super) fn ink(cx: &PaintCx<'_>, available: bool) -> Color {
    cx.color(if available { Token::Text } else { Token::Muted })
}

/// The share of a box's free room that is left of a line narrower than
/// the box, which lies in it as `align` says, read in `direction`.
pub(super) fn free_before(align: TextAlign, direction: Direction) -> f64 {
    let before = match align {
        TextAlign::Start => 0.0,
        TextAlign::Center => 0.5,
        TextAlign::End => 1.0,
    };
    match direction {
        Direction::LeftToRight => before,
        Direction::RightToLeft => 1.0 - before,
    }
}

/// The box of a field of `size` and the text's box in it, inset by the
/// room the box keeps around its text: `start` before it and `end` after
/// it, across, for a button of the look.
pub(super) fn text_box(size: Size, start: f64, end: f64, line: f64) -> Rect {
    let width = (size.width - start - end).max(0.0);
    let pad = ((size.height - line) / 2.0).clamp(0.0, PAD_Y);
    Rect::new(Point::new(start, pad), Size::new(width, (size.height - 2.0 * pad).max(0.0)))
}
