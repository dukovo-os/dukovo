// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words in a color that says how something stands: red for a name that
//! cannot be given, amber for a drive that is nearly full. The words say it
//! too, since a color alone tells nothing to many.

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

/// What is said, how it looks and its color.
type Said = (Text, TextStyle, Token);

/// `words` in `style` and in the color `tone`, over as many lines as they
/// need.
pub fn toned<V: Commands>(words: Text, style: TextStyle, tone: Token) -> Element<V> {
    <Toned as Widget<V>>::element_with((words, style, tone), [])
}

struct Toned {
    said: Said,
    laid: Option<TextLayout>,
}

impl<C: Commands> Widget<C> for Toned {
    type Element = Said;

    fn build(said: &Said, _cx: &mut BuildCx<'_>) -> Self {
        Toned { said: said.clone(), laid: None }
    }

    fn update(&mut self, said: &Said, cx: &mut UpdateCx<'_>) {
        if self.said != *said {
            self.said = said.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let (words, style) = (cx.words(&self.said.0), &self.said.1);
        let mut laid = cx.layout_text(&words, style, None);
        let mut width = laid.width();
        if width > room.max.width {
            // Where text runs leftward its lines end at the far side of this
            // width, so all of it is taken.
            width = room.max.width;
            laid = cx.layout_text(&words, style, Some(width));
        }
        let size = Size::new(width, laid.height());
        self.laid = Some(laid);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let at = cx.bounds().origin;
        cx.draw_text(painter, laid, at, cx.color(self.said.2));
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_role(Role::Label);
        node.set_name(self.said.0.clone());
    }
}
