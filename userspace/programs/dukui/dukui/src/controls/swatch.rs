// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `swatch(color, description)`: a color from the person's data, a small
//! shape with a border from the tokens (section 15.3). The color is one of
//! the theme's named colors, drawn in the scheme's look of it, or any
//! other.
//!
//! DukUI keeps the color's hue and changes its lightness as far as 3:1
//! contrast with the window's ground needs (`look::data_color`), so a
//! calendar's yellow still shows in the light scheme. In high contrast each
//! distinct color has a pattern of its own as well, so no color carries
//! meaning alone (section 17.3).

use std::any::Any;
use std::rc::Rc;

use dukui_render::geometry::{Circle, Line, Point, Rect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::look::data_color;
use crate::Text;
use crate::access::{self, Role};
use crate::element::{Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::render::Painter;
use crate::style::{Color, DataColor, Outline};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx,
};

/// How wide and tall the shape is, in logical pixels: 0.9 em of the spec's
/// 13 px text.
const SIZE: f64 = 12.0;

/// How many patterns high contrast tells colors apart by.
const PATTERNS: u32 = 4;

/// A swatch, as `swatch(color, description)` makes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Swatch {
    color: DataColor,
    description: Text,
    shape: Outline,
    /// Where the app's code made it.
    made: MadeAt,
}

/// A color from the person's data shown as a dot, described for the screen
/// reader ("Work", "blue"): a [`NamedColor`](crate::style::NamedColor) or
/// any [`Color`].
#[track_caller]
pub fn swatch(color: impl Into<DataColor>, description: impl Into<Text>) -> Swatch {
    Swatch {
        color: color.into(),
        description: description.into(),
        shape: Outline::Circle,
        made: MadeAt::here(),
    }
}

impl Swatch {
    /// Draws a chip of `shape`, as `Outline::Rounded(Corner::Button)`,
    /// instead of a dot.
    #[must_use]
    pub fn shape(mut self, shape: Outline) -> Swatch {
        self.shape = shape;
        self
    }
}

impl<C> IntoElement<C> for Swatch {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        Element::new(Kind::Widget(Rc::new(self)), Vec::new(), false).made(made)
    }
}

impl ElementKind for Swatch {
    fn name(&self) -> &'static str {
        "swatch"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(self.clone())
    }
}

/// Which of the patterns a color wears in high contrast: the same color
/// always wears the same.
fn pattern_of(color: Color) -> u32 {
    let [red, green, blue] = color.srgb_channels();
    let byte = |channel: f32| (channel * 255.0).round() as u32;
    (byte(red) * 3 + byte(green) * 5 + byte(blue) * 7) % PATTERNS
}

impl AnyWidget for Swatch {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(next) = element.downcast_ref::<Swatch>() else { return };
        if next.shape != self.shape {
            cx.relayout();
        } else if next.color != self.color {
            cx.repaint();
        }
        if next.description != self.description {
            cx.accessibility_changed();
        }
        *self = next.clone();
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(SIZE, SIZE))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let outline = self.shape.path(bounds, cx.inherited.tokens);
        let color = self.color.in_scheme(cx.inherited.tokens);
        let fill = data_color(color, cx.color(Token::Background));
        painter.fill(&outline, fill);
        if cx.high_contrast() {
            painter.clip(&outline, |painter| {
                paint_pattern(cx, painter, bounds, pattern_of(color));
            });
        }
        let border = cx.color(Token::Text).with_alpha(0.35);
        let edge = self.shape.path(bounds.inset(0.5), cx.inherited.tokens);
        painter.stroke(
            &edge,
            if cx.high_contrast() { cx.color(Token::Text) } else { border },
            &StrokeStyle::new(1.0),
        );
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Image);
        node.set_name(self.description.clone());
    }
}

/// Draws pattern `number` over the swatch in the window's ground color,
/// which is black in high contrast.
fn paint_pattern(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, number: u32) {
    let ink = cx.color(Token::Background);
    let style = StrokeStyle::new(1.5);
    let center = bounds.center();
    match number {
        0 => {
            let (left, right) = (bounds.left(), bounds.right());
            for step in [-4.0, 0.0, 4.0] {
                let line = Line::new(
                    Point::new(left, bounds.bottom() + step),
                    Point::new(right, bounds.top() + step),
                );
                painter.stroke(&line, ink, &style);
            }
        }
        1 => painter.fill(&Circle::new(center, 2.5), ink),
        2 => {
            painter.stroke(
                &Line::new(
                    Point::new(center.x, bounds.top()),
                    Point::new(center.x, bounds.bottom()),
                ),
                ink,
                &style,
            );
            painter.stroke(
                &Line::new(
                    Point::new(bounds.left(), center.y),
                    Point::new(bounds.right(), center.y),
                ),
                ink,
                &style,
            );
        }
        _ => {
            for step in [-3.0, 3.0] {
                let y = center.y + step;
                painter.stroke(
                    &Line::new(Point::new(bounds.left(), y), Point::new(bounds.right(), y)),
                    ink,
                    &style,
                );
            }
        }
    }
}

#[cfg(test)]
pub(super) fn pattern(color: Color) -> u32 {
    pattern_of(color)
}
