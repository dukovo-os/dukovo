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
use settings_file::desktop::Edge;

use super::{black, down, white};
use crate::taskbar::ink::{Cover, Glass};

/// The corners of a panel's frame.
const FRAME_CORNER: f64 = 7.0;

/// The corners of what lies in a frame.
const SHEET_CORNER: f64 = 4.0;

/// A ground, which what is on it covers whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// The taskbar's glass, from one side of the screen to the other.
    Bar {
        /// The edge of the screen that it lies at.
        edge: Edge,
        /// How clear it is, of a hundred.
        transparency: u32,
    },
    /// A panel that opens over the windows, with round corners.
    Frame,
    /// The sheet in a frame, which text is read on. It cuts what is on it
    /// at its corners.
    Sheet,
    /// The strip at the top of a sheet, with a line under it.
    Head,
    /// The strip at the bottom of a sheet, with a line over it.
    Foot,
    /// A card on a sheet, such as a notification in the center.
    Card,
    /// The day that it is, in a month.
    Today,
    /// A dark plate with round ends for white words over the still screen,
    /// which may be of any color.
    Plate,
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
            Ground::Bar { edge, transparency } => bar(cx, painter, bounds, (edge, transparency)),
            Ground::Frame => frame(cx, painter, bounds),
            Ground::Sheet => {
                sheet(cx, painter, bounds);
                let within = RoundedRect::new(bounds.inset(1.0), SHEET_CORNER - 1.0);
                painter.clip(&within, |painter| cx.paint_child(0, painter));
                return;
            }
            Ground::Head => strip(cx, painter, bounds, bounds.bottom() - 1.0),
            Ground::Foot => strip(cx, painter, bounds, bounds.top()),
            Ground::Card => {
                painter.fill(&RoundedRect::new(bounds, 3.0), cx.color(Token::Pane));
                let edge = RoundedRect::new(bounds.inset(0.5), 3.0);
                painter.stroke(&edge, cx.color(Token::Border), &StrokeStyle::new(1.0));
            }
            Ground::Today => {
                painter.fill(&RoundedRect::new(bounds, 3.0), cx.color(Token::Accent));
            }
            Ground::Plate => plate(cx, painter, bounds),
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

/// The ground of a panel that lets nothing through, in the window color and
/// as strong as the person chose it, always dark enough for white words.
fn solid(cx: &PaintCx<'_>, rect: &Rect) -> Gradient {
    let glass = Glass::of(cx.scheme() == Scheme::Light, shell::window_color(cx));
    let [top, bottom] = glass.solid;
    down(rect, [(0.0, top), (1.0, bottom)])
}

fn line_across(rect: &Rect, top: f64, height: f64) -> Rect {
    Rect::new(Point::new(rect.left(), top), Size::new(rect.width(), height))
}

/// A line along the inner edge of the bar `rect`, which lies at `edge` of
/// the screen: `wide`, and `within` from that edge.
fn along(rect: &Rect, edge: Edge, within: f64, wide: f64) -> Rect {
    let column = |left| Rect::new(Point::new(left, rect.top()), Size::new(wide, rect.height()));
    match edge {
        Edge::Bottom => line_across(rect, rect.top() + within, wide),
        Edge::Top => line_across(rect, rect.bottom() - within - wide, wide),
        Edge::Left => column(rect.right() - within - wide),
        Edge::Right => column(rect.left() + within),
    }
}

fn bar(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, (edge, transparency): (Edge, u32)) {
    if cx.scheme() == Scheme::HighContrast {
        painter.fill(&rect, cx.color(Token::Background));
        painter.fill(&along(&rect, edge, 0.0, 2.0), cx.color(Token::Text));
        return;
    }
    let light = cx.scheme() == Scheme::Light;
    let Glass { shade, tint, shine: [above, middle, below, bottom], solid } =
        Glass::of(light, shell::window_color(cx));
    let cover = Cover::of(if cx.reduce_transparency() { 0 } else { transparency });
    let part = cover.glass;
    // Under the glass, so that a solid bar looks as a clear one does.
    if cover.solid > 0.0 {
        let [top, bottom] = solid.map(|color| color.with_alpha(cover.solid));
        painter.fill(&rect, down(&rect, [(0.0, top), (1.0, bottom)]));
    }
    for (color, share) in [shade, tint] {
        painter.fill(&rect, color.with_alpha(share * part));
    }
    let (lit, dim) = (|share| white(share * part), |share| black(share * part));
    let shine = down(
        &rect,
        [(0.0, lit(above)), (0.5, lit(middle)), (0.52, dim(below)), (1.0, dim(bottom))],
    );
    painter.fill(&rect, shine);
    let line =
        if light { white(0.35 * part) } else { Color::rgb8(150, 200, 255).with_alpha(0.25 * part) };
    painter.fill(&along(&rect, edge, 0.0, 1.0), line);
    painter.fill(&along(&rect, edge, 1.0, 1.0), black(0.4 * part));
}

fn frame(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let shape = RoundedRect::new(rect, FRAME_CORNER);
    if cx.scheme() == Scheme::HighContrast {
        painter.fill(&shape, cx.color(Token::Background));
        let edge = RoundedRect::new(rect.inset(1.0), FRAME_CORNER - 1.0);
        painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(2.0));
        return;
    }
    painter.fill(&shape, solid(cx, &rect));
    // The light is as deep at the top of a tall panel as of a low one.
    let light = cx.scheme() == Scheme::Light;
    let (shine, deep) = (if light { 0.3 } else { 0.18 }, (24.0 / rect.height()).min(0.5));
    painter.fill(&shape, down(&rect, [(0.0, white(shine)), (deep, white(0.0))]));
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

fn plate(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let radius = rect.height() / 2.0;
    let shape = RoundedRect::new(rect, radius);
    if cx.scheme() == Scheme::HighContrast {
        painter.fill(&shape, cx.color(Token::Background));
        let edge = RoundedRect::new(rect.inset(0.5), radius - 0.5);
        painter.stroke(&edge, cx.color(Token::Text), &StrokeStyle::new(1.0));
    } else {
        painter.fill(&shape, black(0.6));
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
