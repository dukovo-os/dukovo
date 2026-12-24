// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The cap that shows a row's keys, as the drawing has it: one box around
//! all of them, orange where the person changed them, and blue while it
//! waits for others.

use dukui::access::Node;
use dukui::layout::{Point, RoundedRect, Size};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, TextLayout,
    UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement, Text, TextStyle};

/// The room beside the words, and over and under them.
const SIDE: f64 = 8.0;
const OVER: f64 = 2.0;

/// What a cap says besides its keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::pages) enum Shows {
    /// Keys as they were built, or that the person gave to something.
    Plain,
    /// Keys that the person changed.
    Changed,
    /// That it waits for keys.
    Waits,
}

/// Words in a cap.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::pages) struct Cap {
    words: Text,
    shows: Shows,
}

/// `words` in a cap that `shows` more.
pub(in crate::pages) fn cap(words: Text, shows: Shows) -> Cap {
    Cap { words, shows }
}

impl<C: Commands> IntoElement<C> for Cap {
    fn into_element(self) -> Element<C> {
        <Capped as Widget<C>>::element(self)
    }
}

/// The widget half.
struct Capped {
    cap: Cap,
    laid: Option<TextLayout>,
}

/// The colors of the line, the words and the ground.
fn colors(cx: &PaintCx<'_>, shows: Shows) -> (Color, Color, Color) {
    let clear = Color::rgb8(0, 0, 0).with_alpha(0.0);
    match (cx.scheme(), shows) {
        (_, Shows::Plain) => (cx.color(Token::Border), cx.color(Token::Muted), clear),
        (Scheme::HighContrast, Shows::Changed) => {
            (cx.color(Token::Text), cx.color(Token::Text), clear)
        }
        (Scheme::HighContrast, Shows::Waits) => {
            (cx.color(Token::Focus), cx.color(Token::Text), clear)
        }
        (Scheme::Light, Shows::Changed) => (Color::hex("#b8690b"), Color::hex("#8a4a00"), clear),
        (Scheme::Light, Shows::Waits) => {
            (cx.color(Token::Focus), cx.color(Token::Text), Color::hex("#d6e8fb"))
        }
        (_, Shows::Changed) => (Color::hex("#ffb866"), Color::hex("#ffd9a8"), clear),
        (_, Shows::Waits) => {
            (Color::hex("#7cc0ff"), Color::rgb8(255, 255, 255), Color::hex("#17406e"))
        }
    }
}

impl<C: Commands> Widget<C> for Capped {
    type Element = Cap;

    fn build(element: &Cap, _cx: &mut BuildCx<'_>) -> Self {
        Capped { cap: element.clone(), laid: None }
    }

    fn update(&mut self, element: &Cap, cx: &mut UpdateCx<'_>) {
        if self.cap != *element {
            self.cap = element.clone();
            cx.relayout();
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let words = cx.words(&self.cap.words);
        let laid = self.laid.insert(cx.layout_text(&words, &TextStyle::caption(), None));
        room.fit(Size::new(laid.width() + 2.0 * SIDE, laid.height() + 2.0 * OVER))
    }

    fn baseline(&self) -> Option<f64> {
        self.laid.as_ref().map(|laid| OVER + laid.baseline())
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let (bounds, (line, ink, ground)) = (cx.bounds(), colors(cx, self.cap.shows));
        let edge = RoundedRect::new(bounds.inset(0.5), 3.0);
        painter.fill(&edge, ground);
        painter.stroke(&edge, line, &StrokeStyle::new(1.0));
        let left = bounds.left() + (bounds.width() - laid.width()) / 2.0;
        cx.draw_text(painter, laid, Point::new(left, bounds.top() + OVER), ink);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_name(self.cap.words.clone());
    }
}
