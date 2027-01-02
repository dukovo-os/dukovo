// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The characters of code that do not show by themselves: spaces that are
//! no space, letters of no width, and signs that turn the order of the
//! letters around, with which code can read otherwise than it runs.
//!
//! The text is laid out with a letter of as many bytes in place of each
//! ([`stand_ins`]), so every place in it stays where it is, nothing turns
//! around and each has a width. That letter is not drawn; a mark is, and the
//! card there and the reader say the character's name. The document itself
//! keeps what it has. When a mark is missing, look at [`name`]; when a
//! letter shows in a mark's place, at `Dressed::colors`.
//!
//! The marks of spaces and tabs, which an app shows with `.show_spaces`, are
//! here too.

use std::borrow::Cow;
use std::ops::Range;

use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::edit::Block;

use super::drawing::Dressed;
use super::widget::EditorWidget;
use crate::Text;
use crate::render::Painter;
use crate::style::Token;
use crate::widget::{EventCx, PaintCx};

/// The message that names `character`, which comes after `before`, when it
/// does not show. One that ends a line of a document is in no line of it, but
/// may be in a line of a text whose lines end at `\n` alone.
fn name(character: char, before: Option<char>) -> Option<&'static str> {
    Some(match character {
        '\t' | '\n' => return None,
        '\u{0}'..='\u{1f}' | '\u{7f}'..='\u{9f}' => "dukui-hidden-control",
        '\u{a0}' => "dukui-hidden-no-break-space",
        '\u{202f}' => "dukui-hidden-narrow-no-break-space",
        '\u{2000}'..='\u{200a}' | '\u{205f}' => "dukui-hidden-other-space",
        '\u{ad}' => "dukui-hidden-soft-hyphen",
        '\u{200b}' => "dukui-hidden-zero-width-space",
        // These two shape the letters of many scripts and join emoji; only
        // after a Latin letter have they nothing to do.
        '\u{200c}' if before.is_none_or(|letter| letter.is_ascii()) => {
            "dukui-hidden-zero-width-non-joiner"
        }
        '\u{200d}' if before.is_none_or(|letter| letter.is_ascii()) => {
            "dukui-hidden-zero-width-joiner"
        }
        '\u{2060}' => "dukui-hidden-word-joiner",
        '\u{feff}' => "dukui-hidden-byte-order-mark",
        '\u{200e}' => "dukui-hidden-left-to-right-mark",
        '\u{200f}' | '\u{61c}' => "dukui-hidden-right-to-left-mark",
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' => "dukui-hidden-turns-order",
        '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}' => "dukui-hidden-filler",
        '\u{180e}'
        | '\u{2028}'
        | '\u{2029}'
        | '\u{2061}'..='\u{2064}'
        | '\u{fff9}'..='\u{fffb}'
        | '\u{e0000}'..='\u{e007f}' => "dukui-hidden-invisible",
        _ => return None,
    })
}

/// Whether `character` is a space, only not the usual one.
fn is_space(character: char) -> bool {
    matches!(character, '\u{a0}' | '\u{2000}'..='\u{200a}' | '\u{202f}' | '\u{205f}')
}

/// The characters of `text` that do not show, each with where it starts and
/// its name. Text with none costs one look at its bytes.
pub(in crate::controls) fn hidden_in(
    text: &str,
) -> impl Iterator<Item = (usize, char, &'static str)> + '_ {
    let plain = text.bytes().all(|byte| (b' '..0x7f).contains(&byte) || byte == b'\t');
    let mut before = None;
    let looked = if plain { "" } else { text };
    looked.char_indices().filter_map(move |(at, character)| {
        let named = name(character, before);
        before = Some(character);
        named.map(|name| (at, character, name))
    })
}

/// `text` with a letter that has a width, and no direction of its own, in
/// place of each character that does not show.
pub(in crate::controls) fn stand_ins(text: &str) -> Cow<'_, str> {
    let mut shown = Cow::Borrowed(text);
    for (at, character, _) in hidden_in(text) {
        let stand_in = match character.len_utf8() {
            1 => "?",
            2 => "¬",
            3 => "•",
            _ => "𝌆",
        };
        shown.to_mut().replace_range(at..at + character.len_utf8(), stand_in);
    }
    shown
}

/// Draws the mark of `character`, which does not show, in `place`.
pub(in crate::controls) fn paint_mark(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    character: char,
    place: Rect,
) {
    if is_space(character) {
        low_bracket(cx, painter, place);
        return;
    }
    let shape = RoundedRect::new(place.inset(1.0), 2.0);
    painter.fill(&shape, cx.color(Token::WarnSoft));
    painter.stroke(&shape, cx.color(Token::Warn), &StrokeStyle::new(1.0));
    let middle = place.center();
    let at = Point::new(middle.x - 1.0, middle.y - 1.0);
    painter.fill(&Rect::new(at, Size::new(2.0, 2.0)), cx.color(Token::Warn));
}

/// Draws a bracket that lies open at the foot of `place`: a space that is not
/// the usual one.
fn low_bracket(cx: &PaintCx<'_>, painter: &mut Painter<'_>, place: Rect) {
    let (left, right, foot) = (place.left() + 1.5, place.right() - 1.5, place.bottom() - 4.0);
    let mut path = Path::new();
    path.move_to(Point::new(left, foot - 3.0));
    path.line_to(Point::new(left, foot));
    path.line_to(Point::new(right, foot));
    path.line_to(Point::new(right, foot - 3.0));
    painter.stroke(&path, cx.color(Token::Muted), &StrokeStyle::new(1.0));
}

impl Dressed<'_, '_> {
    /// The characters of `block` that do not show, as bytes of the document.
    pub(super) fn hidden(&self, block: &Block) -> Vec<(Range<usize>, char)> {
        let text = self.widget.work.slice(block.range.clone());
        let start = block.range.start;
        hidden_in(&text)
            .map(|(at, one, _)| (start + at..start + at + one.len_utf8(), one))
            .collect()
    }

    /// Draws the marks of the characters that do not show, and of the spaces
    /// and tabs where the app shows them.
    pub(super) fn paint_hidden(&self, painter: &mut Painter<'_>, block: &Block, corner: Point) {
        for (range, character) in self.hidden(block) {
            for place in Self::places(block, corner, range) {
                paint_mark(self.cx, painter, character, place);
            }
        }
        if self.widget.kind.code.as_ref().is_some_and(|code| code.show_spaces) {
            self.paint_spaces(painter, block, corner);
        }
    }

    /// Draws a dot in each space and an arrow through each tab.
    fn paint_spaces(&self, painter: &mut Painter<'_>, block: &Block, corner: Point) {
        let text = self.widget.work.slice(block.range.clone());
        let ink = self.cx.color(Token::Muted);
        for (at, _) in text.bytes().enumerate().filter(|(_, byte)| matches!(byte, b' ' | b'\t')) {
            let tab = text.as_bytes()[at] == b'\t';
            let start = block.range.start + at;
            for place in Self::places(block, corner, start..start + 1) {
                let middle = place.center();
                if !tab {
                    let dot = Point::new(middle.x - 0.75, middle.y - 0.75);
                    painter.fill(&Rect::new(dot, Size::new(1.5, 1.5)), ink);
                    continue;
                }
                let tip = place.right() - 2.0;
                let mut path = Path::new();
                path.move_to(Point::new(place.left() + 2.0, middle.y));
                path.line_to(Point::new(tip, middle.y));
                path.move_to(Point::new(tip - 2.5, middle.y - 2.5));
                path.line_to(Point::new(tip, middle.y));
                path.line_to(Point::new(tip - 2.5, middle.y + 2.5));
                let style = StrokeStyle::new(1.0).cap(Cap::Round).join(Join::Round);
                painter.stroke(&path, ink, &style);
            }
        }
    }
}

impl EditorWidget {
    /// The name and the code of the character at `at`, when it does not
    /// show.
    pub(super) fn hidden_at(&self, at: usize) -> Option<Text> {
        let rope = self.work.rope();
        let place = rope.byte_to_char(at);
        let character = rope.get_char(place)?;
        if matches!(character, '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}') {
            return None;
        }
        let before = place.checked_sub(1).and_then(|before| rope.get_char(before));
        let name = name(character, before)?;
        let code = Text::data(&format!("U+{:04X}", u32::from(character)));
        let named = Text::message("dukui-hidden-named").arg("name", Text::message(name));
        Some(named.arg("code", code))
    }

    /// Says the name of the character the cursor came before, when it does
    /// not show.
    pub(super) fn say_hidden(&self, cx: &mut EventCx<'_>) {
        if let Some(says) = self.hidden_at(self.input.editing.selections()[0].head) {
            cx.announce(says);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stand_in_has_as_many_bytes() {
        let text = "a\u{a0}b\u{200b}c\u{1}d\u{202e}e\u{e0041}f\t\u{ad}";
        let shown = stand_ins(text);
        assert_eq!(shown, "a¬b•c?d•e𝌆f\t¬");
        assert_eq!(shown.len(), text.len());
        assert!(matches!(stand_ins("fn main() {\t}"), Cow::Borrowed(_)));
        assert!(matches!(stand_ins("zwölf 日本"), Cow::Borrowed(_)));
    }

    #[test]
    fn a_joiner_with_work_to_do_is_left_alone() {
        let family = "👩\u{200d}👧";
        assert_eq!(stand_ins(family), family);
        let persian = "می\u{200c}خواهم";
        assert_eq!(stand_ins(persian), persian);
        assert_eq!(stand_ins("a\u{200d}b"), "a•b");
    }
}
