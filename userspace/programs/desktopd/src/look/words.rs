// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Words in the colors that a panel needs besides the text's: white ones on
//! the taskbar and on a panel's frame, with a shadow around them that keeps
//! them read over any picture and any window color, and on a sheet the
//! links and the headings. Over a light picture those on a clear taskbar are
//! dark ([`toned`](super::toned)).

use dukui::access::{Node, Role};
use dukui::layout::{Point, Size};
use dukui::render::Painter;
use dukui::style::Color;
use dukui::style::{Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, LayoutCx, PaintCx,
    TextLayout, UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement, Text, TextStyle, Weight};

use super::{black, white};
use crate::taskbar::ink::Ink;

/// How wide the shadow around the words is blurred.
const HALO: f64 = 3.0;

/// The color of what is said of something not saved.
const AMBER: Color = Color::rgb8(0xff, 0xd9, 0xa8);

/// What the words are drawn in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drawn {
    /// Nearly black, with a light shadow under it.
    Dark,
    /// White, with a dark shadow under it.
    White,
    /// White, with a wide dark halo besides.
    Halo,
    /// Light amber, with a dark shadow under it.
    Amber,
    /// The color of a theme's token, for words on a sheet.
    Theme(Token),
}

/// Words on the taskbar or a frame, or in a color of the theme, on one
/// line or, for [`Words::two_lines`], on two. What does not fit in their
/// room ends in an ellipsis.
#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    words: Text,
    style: TextStyle,
    ink: Drawn,
    centered: bool,
    said: bool,
    /// How high each line is, for words on two of them.
    two_lines: Option<f64>,
}

/// `words` in white.
#[must_use]
pub fn words(words: impl Into<Text>) -> Words {
    Words::of(words.into(), TextStyle::body(), Drawn::White)
}

/// `words` smaller and in amber, on a frame, for what is not saved.
#[must_use]
pub fn unsaved(words: impl Into<Text>) -> Words {
    Words::of(words.into(), TextStyle::caption().size(11.5), Drawn::Amber)
}

/// `words` as a link looks, for something to press on a sheet.
#[must_use]
pub fn link(words: impl Into<Text>) -> Words {
    Words::of(words.into(), TextStyle::body(), Drawn::Theme(Token::Link))
}

/// `words` as the heading of a part of a sheet.
#[must_use]
pub fn heading(words: impl Into<Text>) -> Words {
    let style = TextStyle::body().weight(Weight::Semibold);
    Words::of(words.into(), style, Drawn::Theme(Token::Instruction))
}

/// `words` as the small heading over a group of results.
#[must_use]
pub fn small_heading(words: impl Into<Text>) -> Words {
    let style = TextStyle::caption().size(11.0).weight(Weight::Semibold);
    Words::of(words.into(), style, Drawn::Theme(Token::Muted))
}

/// `words` in the text's own color, for a name on a sheet.
#[must_use]
pub fn name(words: impl Into<Text>) -> Words {
    let style = TextStyle::body().size(12.0).weight(Weight::Semibold);
    Words::of(words.into(), style, Drawn::Theme(Token::Text))
}

/// [`name`] on the accent color.
#[must_use]
pub fn on_accent(words: impl Into<Text>) -> Words {
    Words { ink: Drawn::Theme(Token::OnAccent), ..name(words) }
}

/// `words` smaller and dimmer than the text, for what stands beside it.
#[must_use]
pub fn aside(words: impl Into<Text>) -> Words {
    Words::of(words.into(), TextStyle::caption().size(11.0), Drawn::Theme(Token::Muted))
}

impl Words {
    fn of(words: Text, style: TextStyle, ink: Drawn) -> Words {
        Words { words, style, ink, centered: false, said: true, two_lines: None }
    }

    /// In `style`, whose color is not used.
    #[must_use]
    pub fn style(self, style: TextStyle) -> Words {
        Words { style, ..self }
    }

    /// With a wide dark halo, for a ground with little shade of its own.
    #[must_use]
    pub fn halo(self) -> Words {
        Words { ink: Drawn::Halo, ..self }
    }

    /// In `ink`, which says what the taskbar's words are read in.
    #[must_use]
    pub fn in_ink(self, ink: Ink) -> Words {
        let ink = if ink == Ink::Dark { Drawn::Dark } else { Drawn::White };
        Words { ink, ..self }
    }

    /// Left out by the screen reader, which has them from what they are on.
    #[must_use]
    pub fn unsaid(self) -> Words {
        Words { said: false, ..self }
    }

    /// On two lines where one does not hold them, broken at a space where
    /// there is one, each line `line` high.
    #[must_use]
    pub fn two_lines(self, line: f64) -> Words {
        Words { two_lines: Some(line), ..self }
    }

    /// In the middle of their room.
    #[must_use]
    pub fn centered(self) -> Words {
        Words { centered: true, ..self }
    }

    /// How high the line of `laid` is.
    fn line_of(&self, laid: &TextLayout) -> f64 {
        self.two_lines.unwrap_or_else(|| laid.height())
    }
}

impl<V: Commands> IntoElement<V> for Words {
    fn into_element(self) -> Element<V> {
        <Written as Widget<V>>::element(self)
    }
}

impl Written {
    fn draw<'a>(
        &self,
        cx: &mut PaintCx<'a>,
        painter: &mut Painter<'_>,
        laid: &TextLayout,
        at: Point,
    ) {
        if let Drawn::Theme(token) = self.words.ink {
            cx.draw_text(painter, laid, at, cx.ink(token));
            return;
        }
        if cx.scheme() == Scheme::HighContrast {
            cx.draw_text(painter, laid, at, cx.ink(Token::Text));
            return;
        }
        if self.words.ink == Drawn::Halo {
            painter.blur(HALO, |painter| cx.draw_text(painter, laid, at, black(0.85)));
        }
        let (ink, shadow) = match self.words.ink {
            Drawn::Dark => (Ink::Dark.color(), white(0.5)),
            Drawn::Amber => (AMBER, black(0.6)),
            _ => (Ink::Light.color(), black(0.6)),
        };
        cx.draw_text(painter, laid, Point::new(at.x, at.y + 1.0), shadow);
        cx.draw_text(painter, laid, at, ink);
    }
}

/// The widget half.
struct Written {
    words: Words,
    /// Each line, from the top.
    laid: Vec<TextLayout>,
}

impl<C: Commands> Widget<C> for Written {
    type Element = Words;

    fn build(element: &Words, _cx: &mut BuildCx<'_>) -> Self {
        Written { words: element.clone(), laid: Vec::new() }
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
        let fits = |words: &str| lay(words).width() <= room.max_width();
        let ends_of = |words: &str| words.char_indices().map(|(at, _)| at).collect::<Vec<_>>();
        let mut rest = words.as_str();
        let mut laid = Vec::new();
        if self.words.two_lines.is_some() && !fits(rest) {
            // At the last space that fits, or else within a word.
            let spaces = rest.match_indices(' ').map(|(at, _)| at);
            let space = spaces.take_while(|&at| fits(&rest[..at])).last();
            let end = space.unwrap_or_else(|| {
                let ends = ends_of(rest);
                let most = ends.partition_point(|&end| fits(&rest[..end]));
                ends[most.saturating_sub(1).max(1).min(ends.len() - 1)]
            });
            laid.push(lay(rest[..end].trim_end()));
            rest = rest[end..].trim_start();
        }
        if fits(rest) {
            laid.push(lay(rest));
        } else {
            // The most letters that fit with the ellipsis after them.
            let ends = ends_of(rest);
            let cut = |end: usize| format!("{}\u{2026}", rest[..end].trim_end());
            let most = ends.partition_point(|&end| fits(&cut(end)));
            laid.push(lay(&cut(ends[most.saturating_sub(1)])));
        }
        let width = laid.iter().map(TextLayout::width).fold(0.0, f64::max);
        let height = laid.iter().map(|laid| self.words.line_of(laid)).sum();
        self.laid = laid;
        room.fit(Size::new(width, height))
    }

    fn baseline(&self) -> Option<f64> {
        let first = self.laid.first()?;
        Some(first.baseline() + (self.words.line_of(first) - first.height()) / 2.0)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let height: f64 = self.laid.iter().map(|laid| self.words.line_of(laid)).sum();
        let mut top = bounds.top() + (bounds.height() - height) / 2.0;
        for laid in &self.laid {
            let room = bounds.width() - laid.width();
            let left = match cx.direction() {
                _ if self.words.centered => bounds.left() + room / 2.0,
                Direction::LeftToRight => bounds.left(),
                Direction::RightToLeft => bounds.left() + room,
            };
            let line = self.words.line_of(laid);
            self.draw(cx, painter, laid, Point::new(left, top + (line - laid.height()) / 2.0));
            top += line;
        }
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
