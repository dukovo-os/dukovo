// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words in the color of what is wrong, which DukUI's text has none of.

use dukui::TextStyle;
use dukui::access::{Node, Role};
use dukui::layout::Size;
use dukui::prelude::*;
use dukui::render::Painter;
use dukui::style::Token;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, TextLayout,
    UpdateCx, Widget,
};

/// `words` in red and in `style`, over as many lines as they need.
pub fn red<V: Commands>(words: &Text, style: TextStyle) -> Element<V> {
    <Red as Widget<V>>::element_with((words.clone(), style), [])
}

struct Red {
    words: Text,
    style: TextStyle,
    laid: Option<TextLayout>,
}

impl<C: Commands> Widget<C> for Red {
    type Element = (Text, TextStyle);

    fn build((words, style): &(Text, TextStyle), _cx: &mut BuildCx<'_>) -> Self {
        Red { words: words.clone(), style: style.clone(), laid: None }
    }

    fn update(&mut self, (words, style): &(Text, TextStyle), cx: &mut UpdateCx<'_>) {
        if self.words != *words || self.style != *style {
            self.words = words.clone();
            self.style = style.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let width = room.max.width.is_finite().then_some(room.max.width);
        let laid = cx.layout_text(&cx.words(&self.words), &self.style, width);
        let size = Size::new(laid.width(), laid.height());
        self.laid = Some(laid);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let at = cx.bounds().origin;
        cx.draw_text(painter, laid, at, cx.color(Token::Bad));
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Label);
        node.set_name(self.words.clone());
    }
}
