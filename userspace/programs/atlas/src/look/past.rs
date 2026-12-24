// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stands out in a folder that shows as it was, all in one amber: the
//! edge of its address, the band over its files, and the word on a file
//! that is gone since.

use dukui::TextStyle;
use dukui::access::{Node, Role};
use dukui::layout::{Point, RoundedRect, Size};
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, TextLayout,
    UpdateCx, Widget,
};

/// The room between the word and its frame, across and down.
const INSET: (f64, f64) = (5.0, 1.0);

/// The amber.
pub(super) fn amber(cx: &PaintCx<'_>) -> Color {
    match cx.scheme() {
        Scheme::Dark => Color::hex("#ffb866"),
        _ => cx.color(Token::Warn),
    }
}

/// `words` in a thin amber frame, for one row.
pub fn tag<V: Commands>(words: Text) -> Element<V> {
    <Tag as Widget<V>>::element_with(words, [])
}

struct Tag {
    words: Text,
    laid: Option<TextLayout>,
}

impl<C: Commands> Widget<C> for Tag {
    type Element = Text;

    fn build(words: &Text, _cx: &mut BuildCx<'_>) -> Self {
        Tag { words: words.clone(), laid: None }
    }

    fn update(&mut self, words: &Text, cx: &mut UpdateCx<'_>) {
        if self.words != *words {
            self.words = words.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let words = cx.words(&self.words);
        let laid = cx.layout_text(&words, &TextStyle::caption(), None);
        let size = Size::new(laid.width() + 2.0 * INSET.0, laid.height() + 2.0 * INSET.1);
        self.laid = Some(laid);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let (bounds, color) = (cx.bounds(), amber(cx));
        let edge = RoundedRect::new(bounds.inset(0.5), 2.5);
        painter.stroke(&edge, color, &StrokeStyle::new(1.0));
        let at = Point::new(bounds.left() + INSET.0, bounds.top() + INSET.1);
        cx.draw_text(painter, laid, at, color);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Label);
        node.set_name(self.words.clone());
    }
}
