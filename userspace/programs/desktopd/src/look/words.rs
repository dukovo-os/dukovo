// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words in the colors that a panel needs besides the text's: white ones on
//! the taskbar and on a panel's frame, with a shadow around them that keeps
//! them read over any picture and any window color, and on a sheet the
//! links and the headings.

use dukui::access::{Node, Role};
use dukui::layout::{Point, Size};
use dukui::render::Painter;
use dukui::style::{Color, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, LayoutCx, PaintCx,
    TextLayout, UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement, Text, TextStyle, Weight};

use super::black;

/// How wide the shadow around the words is blurred.
const HALO: f64 = 3.0;

/// What the words are drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ink {
    /// White, with a dark shadow under it.
    White,
    /// White, with a wide dark halo besides.
    Halo,
    /// The color of a theme's token, for words on a sheet.
    Theme(Token),
}

/// Words on the taskbar or a frame, or in a color of the theme, on one
/// line. What does not fit in their room ends in an ellipsis.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    words: Text,
    style: TextStyle,
    ink: Ink,
    centered: bool,
    said: bool,
}

/// `words` in white.
#[must_use]
pub fn words(words: impl Into<Text>) -> Words {
    Words::of(words.into(), TextStyle::body(), Ink::White)
}

/// `words` as a link looks, for something to press on a sheet.
#[must_use]
pub fn link(words: impl Into<Text>) -> Words {
    Words::of(words.into(), TextStyle::body(), Ink::Theme(Token::Link))
}

/// `words` as the heading of a part of a sheet.
#[must_use]
pub fn heading(words: impl Into<Text>) -> Words {
    let style = TextStyle::body().weight(Weight::Semibold);
    Words::of(words.into(), style, Ink::Theme(Token::Instruction))
}

/// `words` as the small heading over a group of results.
#[must_use]
pub fn small_heading(words: impl Into<Text>) -> Words {
    let style = TextStyle::caption().size(11.0).weight(Weight::Semibold);
    Words::of(words.into(), style, Ink::Theme(Token::Muted))
}

/// `words` in the text's own color, for a name on a sheet.
#[must_use]
pub fn name(words: impl Into<Text>) -> Words {
    let style = TextStyle::body().size(12.0).weight(Weight::Semibold);
    Words::of(words.into(), style, Ink::Theme(Token::Text))
}

/// [`name`] on the accent color.
#[must_use]
pub fn on_accent(words: impl Into<Text>) -> Words {
    Words { ink: Ink::Theme(Token::OnAccent), ..name(words) }
}

/// `words` smaller and dimmer than the text, for what stands beside it.
#[must_use]
pub fn aside(words: impl Into<Text>) -> Words {
    Words::of(words.into(), TextStyle::caption().size(11.0), Ink::Theme(Token::Muted))
}

impl Words {
    fn of(words: Text, style: TextStyle, ink: Ink) -> Words {
        Words { words, style, ink, centered: false, said: true }
    }

    /// In `style`, whose color is not used.
    #[must_use]
    pub fn style(self, style: TextStyle) -> Words {
        Words { style, ..self }
    }

    /// With a wide dark halo, for a ground with little shade of its own.
    #[must_use]
    pub fn halo(self) -> Words {
        Words { ink: Ink::Halo, ..self }
    }

    /// Left out by the screen reader, which has them from what they are on.
    #[must_use]
    pub fn unsaid(self) -> Words {
        Words { said: false, ..self }
    }

    /// In the middle of their room.
    #[must_use]
    pub fn centered(self) -> Words {
        Words { centered: true, ..self }
    }
}

impl<V: Commands> IntoElement<V> for Words {
    fn into_element(self) -> Element<V> {
        <Written as Widget<V>>::element(self)
    }
}

/// The widget half.
struct Written {
    words: Words,
    laid: Option<TextLayout>,
}

impl<C: Commands> Widget<C> for Written {
    type Element = Words;

    fn build(element: &Words, _cx: &mut BuildCx<'_>) -> Self {
        Written { words: element.clone(), laid: None }
    }

    fn update(&mut self, element: &Words, cx: &mut UpdateCx<'_>) {
        if self.words != *element {
            self.words = element.clone();
            cx.relayout();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let words = cx.words(&self.words.words);
        let lay = |words: &str| cx.layout_text(words, &self.words.style, None);
        let mut laid = lay(&words);
        if laid.width() > room.max_width() {
            // The most letters that fit with the ellipsis after them.
            let ends: Vec<usize> = words.char_indices().map(|(at, _)| at).collect();
            let cut = |end: usize| format!("{}\u{2026}", words[..end].trim_end());
            let most = ends.partition_point(|&end| lay(&cut(end)).width() <= room.max_width());
            laid = lay(&cut(ends[most.saturating_sub(1)]));
        }
        let size = room.fit(Size::new(laid.width(), laid.height()));
        self.laid = Some(laid);
        size
    }

    fn baseline(&self) -> Option<f64> {
        self.laid.as_ref().map(TextLayout::baseline)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let Some(laid) = &self.laid else { return };
        let bounds = cx.bounds();
        let room = bounds.width() - laid.width();
        let left = match cx.direction() {
            _ if self.words.centered => bounds.left() + room / 2.0,
            Direction::LeftToRight => bounds.left(),
            Direction::RightToLeft => bounds.left() + room,
        };
        let at = Point::new(left, bounds.top() + (bounds.height() - laid.height()) / 2.0);
        if let Ink::Theme(token) = self.words.ink {
            cx.draw_text(painter, laid, at, cx.ink(token));
            return;
        }
        if cx.scheme() == Scheme::HighContrast {
            cx.draw_text(painter, laid, at, cx.ink(Token::Text));
            return;
        }
        if self.words.ink == Ink::Halo {
            painter.blur(HALO, |painter| cx.draw_text(painter, laid, at, black(0.85)));
        }
        cx.draw_text(painter, laid, Point::new(at.x, at.y + 1.0), black(0.6));
        cx.draw_text(painter, laid, at, Color::rgb8(255, 255, 255));
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        if self.words.said {
            node.set_role(Role::Label);
            node.set_name(self.words.words.clone());
        }
    }
}
