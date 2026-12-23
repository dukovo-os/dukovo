// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a panel and its parts are drawn on.

use dukui::access::Node;
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::render::{Painter, StrokeStyle};
use dukui::shell;
use dukui::style::{Color, Gradient, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement};

use super::{black, down, white};

/// The corners of a panel's frame.
const FRAME_CORNER: f64 = 7.0;

/// The corners of what lies in a frame.
const SHEET_CORNER: f64 = 4.0;

/// A ground, which what is on it covers whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// The taskbar's glass, from one side of the screen to the other.
    Bar,
    /// A panel's glass, with round corners.
    Frame,
    /// The sheet in a frame, which text is read on. It cuts what is on it
    /// at its corners.
    Sheet,
    /// The strip at the top of a sheet, with a line under it.
    Head,
    /// The strip at the bottom of a sheet, with a line over it.
    Foot,
    /// A line that fades out at both ends, between two groups.
    Rule,
    /// A line between two parts of a sheet that lie beside each other.
    Divide,
}

/// `child` on `ground`.
pub fn ground<V: Commands>(ground: Ground, child: impl IntoElement<V>) -> Element<V> {
    <Laid as Widget<V>>::element_with(ground, [child.into_element()])
}

/// The widget half.
struct Laid(Ground);

impl<C: Commands> Widget<C> for Laid {
    type Element = Ground;

    fn build(element: &Ground, _cx: &mut BuildCx<'_>) -> Self {
        Laid(*element)
    }

    fn update(&mut self, element: &Ground, cx: &mut UpdateCx<'_>) {
        if self.0 != *element {
            self.0 = *element;
            cx.repaint();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        match self.0 {
            Ground::Bar => bar(cx, painter, bounds),
            Ground::Frame => frame(cx, painter, bounds),
            Ground::Sheet => {
                sheet(cx, painter, bounds);
                let within = RoundedRect::new(bounds.inset(1.0), SHEET_CORNER - 1.0);
                painter.clip(&within, |painter| cx.paint_child(0, painter));
                return;
            }
            Ground::Head => strip(cx, painter, bounds, bounds.bottom() - 1.0),
            Ground::Foot => strip(cx, painter, bounds, bounds.top()),
            Ground::Rule => rule(cx, painter, bounds),
            Ground::Divide => painter.fill(&bounds, cx.color(Token::Border)),
        }
        cx.paint_child(0, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// What lies over the picture behind the glass, in one scheme.
struct Glass {
    /// The shade that white words need under them.
    shade: Color,
    /// How much of the window color's intensity it takes.
    tint: f64,
}

/// Fills `shape`, which is `rect` with its corners, with glass.
fn glaze(
    cx: &PaintCx<'_>,
    painter: &mut Painter<'_>,
    shape: &RoundedRect,
    glass: &Glass,
    shine: Gradient,
) {
    let (color, intensity) = shell::window_color(cx);
    painter.fill(shape, glass.shade);
    painter.fill(shape, color.with_alpha((intensity * glass.tint) as f32));
    painter.fill(shape, shine);
}

/// The ground of a panel that lets nothing through: dark, for its white
/// words.
fn solid(cx: &PaintCx<'_>, rect: &Rect) -> Gradient {
    let (color, _) = shell::window_color(cx);
    let light = cx.scheme() == Scheme::Light;
    let (top, bottom) = if light { ("#3e5c7e", "#20344d") } else { ("#0a1424", "#08101c") };
    let (more, less) = if light { (0.15, 0.1) } else { (0.45, 0.28) };
    down(
        rect,
        [
            (0.0, Color::mix(Color::hex(top), color, more)),
            (1.0, Color::mix(Color::hex(bottom), color, less)),
        ],
    )
}

fn line_across(rect: &Rect, top: f64, height: f64) -> Rect {
    Rect::new(Point::new(rect.left(), top), Size::new(rect.width(), height))
}

fn bar(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let top = rect.top();
    if cx.scheme() == Scheme::HighContrast {
        painter.fill(&rect, cx.color(Token::Background));
        painter.fill(&line_across(&rect, top, 2.0), cx.color(Token::Text));
        return;
    }
    let light = cx.scheme() == Scheme::Light;
    if cx.reduce_transparency() {
        painter.fill(&rect, solid(cx, &rect));
    } else {
        let (glass, shares) = if light {
            let shade = Color::rgb8(8, 16, 28).with_alpha(0.52);
            (Glass { shade, tint: 0.55 }, [0.22, 0.06, 0.08, 0.04])
        } else {
            let shade = Color::rgb8(2, 6, 14).with_alpha(0.72);
            (Glass { shade, tint: 0.35 }, [0.12, 0.03, 0.10, 0.05])
        };
        let [above, middle, below, bottom] = shares;
        let shine = down(
            &rect,
            [(0.0, white(above)), (0.5, white(middle)), (0.52, black(below)), (1.0, black(bottom))],
        );
        glaze(cx, painter, &RoundedRect::new(rect, 0.0), &glass, shine);
    }
    let edge = if light { white(0.35) } else { Color::rgb8(150, 200, 255).with_alpha(0.25) };
    painter.fill(&line_across(&rect, top, 1.0), edge);
    painter.fill(&line_across(&rect, top + 1.0, 1.0), black(0.4));
}

fn frame(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let shape = RoundedRect::new(rect, FRAME_CORNER);
    if cx.scheme() == Scheme::HighContrast {
        painter.fill(&shape, cx.color(Token::Background));
        let edge = RoundedRect::new(rect.inset(1.0), FRAME_CORNER - 1.0);
        painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(2.0));
        return;
    }
    let light = cx.scheme() == Scheme::Light;
    if cx.reduce_transparency() {
        painter.fill(&shape, solid(cx, &rect));
    } else {
        let (shade, [top, middle, bottom]) = if light {
            (Color::rgb8(8, 16, 28).with_alpha(0.3), [0.40, 0.12, 0.05])
        } else {
            (Color::rgb8(4, 10, 22).with_alpha(0.5), [0.24, 0.07, 0.02])
        };
        // The light is as deep at the top of a tall panel as of a low one.
        let deep = (24.0 / rect.height()).min(0.5);
        let shine = down(&rect, [(0.0, white(top)), (deep, white(middle)), (0.7, white(bottom))]);
        glaze(cx, painter, &shape, &Glass { shade, tint: 1.0 }, shine);
    }
    let (ring, edge) = if light {
        (white(0.4), Color::rgb8(10, 20, 35).with_alpha(0.8))
    } else {
        (Color::rgb8(160, 205, 255).with_alpha(0.28), black(0.9))
    };
    let line = StrokeStyle::new(1.0);
    painter.stroke(&RoundedRect::new(rect.inset(1.5), FRAME_CORNER - 1.5), ring, &line);
    painter.stroke(&RoundedRect::new(rect.inset(0.5), FRAME_CORNER - 0.5), edge, &line);
}

fn sheet(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let shape = RoundedRect::new(rect, SHEET_CORNER);
    let line = StrokeStyle::new(1.0);
    let edge = RoundedRect::new(rect.inset(0.5), SHEET_CORNER - 0.5);
    match cx.scheme() {
        Scheme::Dark => {
            let fill = down(&rect, [(0.0, Color::hex("#14223a")), (1.0, Color::hex("#0d1726"))]);
            painter.fill(&shape, fill);
            let ring = RoundedRect::new(rect.inset(1.5), SHEET_CORNER - 1.5);
            painter.stroke(&ring, Color::rgb8(150, 195, 255).with_alpha(0.12), &line);
            painter.stroke(&edge, black(0.85), &line);
        }
        Scheme::Light => {
            painter.fill(&shape, cx.color(Token::Background));
            painter.stroke(&edge, Color::rgb8(10, 20, 35).with_alpha(0.6), &line);
        }
        _ => {
            painter.fill(&shape, cx.color(Token::Background));
            painter.stroke(&edge, cx.color(Token::Text), &line);
        }
    }
}

/// A strip of a sheet, with its line from `line` down.
fn strip(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, line: f64) {
    let color = |name| shell::color(cx, name);
    painter
        .fill(&rect, down(&rect, [(0.0, color("command-bar.1")), (1.0, color("command-bar.2"))]));
    painter.fill(&line_across(&rect, line, 1.0), color("command-bar.border"));
}

fn rule(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let line = line_across(&rect, rect.center().y.floor(), 1.0);
    let color = match cx.scheme() {
        Scheme::HighContrast => cx.color(Token::Text),
        _ => white(0.4),
    };
    let ends = color.with_alpha(0.0);
    let (left, right) = (Point::new(line.left(), 0.0), Point::new(line.right(), 0.0));
    painter.fill(&line, Gradient::linear(left, right, [(0.0, ends), (0.5, color), (1.0, ends)]));
}
