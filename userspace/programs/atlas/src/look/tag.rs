// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A word in a thin frame that stands behind a name and says one thing of
//! it: that a file is gone since, or that a folder is new.

use dukui::access::{Node, Role};
use dukui::layout::{Point, RoundedRect, Size};
use dukui::prelude::*;
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, TextLayout,
    UpdateCx, Widget,
};
use dukui::{TextStyle, Weight};

use super::past::amber;

/// The room between the word and its frame, across and down.
const INSET: (f64, f64) = (5.0, 1.0);

/// What such a word says of what it is behind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// That it is of the past.
    Past,
    /// That it is new.
    New,
}

impl Tone {
    fn color(self, cx: &PaintCx<'_>) -> Color {
        match self {
            Tone::Past => amber(cx),
            Tone::New => cx.color(Token::Link),
        }
    }

    fn style(self) -> TextStyle {
        match self {
            Tone::Past => TextStyle::caption(),
            Tone::New => TextStyle::caption().weight(Weight::Semibold),
        }
    }
}

/// `words` in a thin frame, both in the color of `tone`, for one row.
pub fn tag<V: Commands>(tone: Tone, words: Text) -> Element<V> {
    <Tag as Widget<V>>::element_with((tone, words), [])
}

struct Tag {
    tone: Tone,
    words: Text,
    laid: Option<TextLayout>,
}

impl<C: Commands> Widget<C> for Tag {
    type Element = (Tone, Text);

    fn build((tone, words): &(Tone, Text), _cx: &mut BuildCx<'_>) -> Self {
        Tag { tone: *tone, words: words.clone(), laid: None }
    }

    fn update(&mut self, (tone, words): &(Tone, Text), cx: &mut UpdateCx<'_>) {
        if self.tone != *tone || self.words != *words {
            self.tone = *tone;
            self.words = words.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let words = cx.words(&self.words);
        let laid = cx.layout_text(&words, &self.tone.style(), None);
        let size = Size::new(laid.width() + 2.0 * INSET.0, laid.height() + 2.0 * INSET.1);
        self.laid = Some(laid);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let (bounds, color) = (cx.bounds(), self.tone.color(cx));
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
