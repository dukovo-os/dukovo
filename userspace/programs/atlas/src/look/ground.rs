// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the parts of the window lie on.

use dukui::access::Node;
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::render::{Painter, StrokeStyle};
use dukui::shell;
use dukui::style::{Color, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement};

use super::past::amber;
use super::{black, down};

/// How wide the edge is of the half that the keyboard is in.
const HALF_EDGE: f64 = 2.0;
/// The corners of a card.
const CARD_CORNER: f64 = 4.0;

/// The ground of a part, which what is on it covers whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// The sidebar and the files of a chooser, with an edge around them. It
    /// cuts what is on it.
    Frame,
    /// A question that stands in a window and not over it.
    Asks,
    /// The head of a folder, with its name: a line under it.
    Head,
    /// The pane at the bottom of the window: a line over it.
    Foot,
    /// The pane at the side of the files, which the handle between the two
    /// sets off.
    Side,
    /// The foot of a window with its buttons: a line over it.
    Area,
    /// The heads of the columns of a list: a line over it and one under it.
    Heads,
    /// What the words over a group leave of their row: a line across it.
    Rule,
    /// The field of the address, on the frame's glass. It cuts what is on
    /// it.
    Field {
        /// Whether it is that of a folder as it was.
        past: bool,
    },
    /// The band over a folder as it was.
    Past,
    /// A card that stands by itself among others, with an edge of its own
    /// until it is chosen: then it lies on the ground of what is chosen.
    Card {
        /// Whether it is.
        chosen: bool,
    },
    /// One of two folders side by side, with a bright edge where the
    /// keyboard is.
    Half {
        /// Whether it is there.
        used: bool,
    },
}

/// `child` on `ground`.
pub fn ground<V: Commands>(ground: Ground, child: impl IntoElement<V>) -> Element<V> {
    <Laid as Widget<V>>::element_with(ground, [child.into_element()])
}

struct Laid(Ground);

impl Laid {
    /// How much of its room the edge takes, which what is on it stays out
    /// of.
    fn edge(&self) -> f64 {
        match self.0 {
            Ground::Head
            | Ground::Foot
            | Ground::Side
            | Ground::Area
            | Ground::Heads
            | Ground::Rule
            | Ground::Past
            | Ground::Card { .. } => 0.0,
            Ground::Field { .. } | Ground::Frame | Ground::Asks => 1.0,
            Ground::Half { .. } => HALF_EDGE,
        }
    }
}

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
        let edge = self.edge();
        let inner = cx.layout_child(0, inside(room, 2.0 * edge));
        cx.place_child(0, Point::new(edge, edge));
        room.fit(Size::new(inner.width + 2.0 * edge, inner.height + 2.0 * edge))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        match self.0 {
            Ground::Head => head(cx, painter, bounds),
            Ground::Foot => foot(cx, painter, bounds),
            Ground::Side => painter.fill(&bounds, cx.color(Token::Pane)),
            Ground::Area => {
                painter.fill(&bounds, cx.color(Token::Area));
                painter.fill(&line(&bounds, bounds.top()), cx.color(Token::AreaBorder));
            }
            Ground::Heads => {
                painter.fill(&bounds, cx.color(Token::Pane));
                for top in [bounds.top(), bounds.bottom() - 1.0] {
                    painter.fill(&line(&bounds, top), cx.color(Token::Border));
                }
            }
            Ground::Rule => {
                let middle = (bounds.top() + bounds.height() / 2.0).floor();
                painter.fill(&line(&bounds, middle), cx.color(Token::Border));
            }
            Ground::Field { past } => {
                field(cx, painter, bounds);
                painter.clip(&bounds.inset(1.0), |painter| cx.paint_child(0, painter));
                if past {
                    let edge = RoundedRect::new(bounds.inset(1.0), 1.5);
                    painter.stroke(&edge, amber(cx), &StrokeStyle::new(2.0));
                }
                return;
            }
            Ground::Past => {
                painter.fill(&bounds, cx.color(Token::Background));
                painter.fill(&bounds, amber(cx).with_alpha(0.1));
                let under = line(&bounds, bounds.bottom() - 1.0);
                painter.fill(&under, amber(cx).with_alpha(0.65));
            }
            Ground::Frame => {
                edge(cx, painter, bounds, Token::Border);
                painter.clip(&bounds.inset(1.0), |painter| cx.paint_child(0, painter));
                return;
            }
            Ground::Asks => {
                painter.fill(&RoundedRect::new(bounds, CARD_CORNER), cx.color(Token::Area));
                edge(cx, painter, bounds, Token::Warn);
            }
            Ground::Card { chosen } => card(cx, painter, bounds, chosen),
            Ground::Half { used } => half(cx, painter, bounds, used),
        }
        cx.paint_child(0, painter);
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// `room` with `less` of its width and of its height taken.
fn inside(room: Constraints, less: f64) -> Constraints {
    let less = |size: Size| Size::new((size.width - less).max(0.0), (size.height - less).max(0.0));
    Constraints { min: less(room.min), max: less(room.max) }
}

/// The line across `rect` that begins at `top`.
fn line(rect: &Rect, top: f64) -> Rect {
    Rect::new(Point::new(rect.left(), top), Size::new(rect.width(), 1.0))
}

fn head(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let ground = cx.color(Token::Background);
    match cx.scheme() {
        Scheme::Dark => painter.fill(&rect, down(&rect, Color::hex("#13203a"), ground)),
        Scheme::Light => painter.fill(&rect, down(&rect, ground, cx.color(Token::Pane))),
        _ => {}
    }
    painter.fill(&line(&rect, rect.bottom() - 1.0), cx.color(Token::Border));
}

fn foot(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let color = |name| shell::color(cx, name);
    painter.fill(&rect, down(&rect, color("command-bar.1"), color("command-bar.2")));
    painter.fill(&line(&rect, rect.top()), color("command-bar.border"));
    if cx.scheme() == Scheme::Dark {
        let shine = Color::rgb8(170, 210, 255).with_alpha(0.1);
        painter.fill(&line(&rect, rect.top() + 1.0), shine);
    }
}

/// The address is read on this ground over any picture behind the window:
/// it lets little through, and nothing in high contrast.
fn field(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect) {
    let shape = RoundedRect::new(rect, 2.0);
    let edge = RoundedRect::new(rect.inset(0.5), 1.5);
    let (fill, border) = match cx.scheme() {
        Scheme::Dark => {
            (Color::rgb8(4, 12, 24).with_alpha(0.72), Color::rgb8(150, 195, 255).with_alpha(0.38))
        }
        Scheme::Light => {
            (Color::rgb8(255, 255, 255).with_alpha(0.88), Color::rgb8(20, 40, 70).with_alpha(0.55))
        }
        _ => (cx.color(Token::Background), cx.color(Token::Text)),
    };
    let fill = if cx.reduce_transparency() { cx.color(Token::Background) } else { fill };
    painter.fill(&shape, fill);
    if cx.scheme() == Scheme::Dark {
        painter.fill(&line(&rect.inset(1.0), rect.top() + 1.0), black(0.35));
    }
    painter.stroke(&edge, border, &StrokeStyle::new(1.0));
}

/// A thin edge in the color `token` around `rect`, inside it.
fn edge(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, token: Token) {
    let shape = RoundedRect::new(rect.inset(0.5), CARD_CORNER - 0.5);
    painter.stroke(&shape, cx.color(token), &StrokeStyle::new(1.0));
}

fn card(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, chosen: bool) {
    if !chosen {
        painter.fill(&RoundedRect::new(rect, CARD_CORNER), cx.color(Token::Pane));
        edge(cx, painter, rect, Token::Border);
    }
}

fn half(cx: &PaintCx<'_>, painter: &mut Painter<'_>, rect: Rect, used: bool) {
    let color = match cx.scheme() {
        _ if !used => return,
        Scheme::Dark => Color::hex("#6fb6f5"),
        Scheme::Light => cx.color(Token::Accent),
        _ => cx.color(Token::Focus),
    };
    painter.stroke(&rect.inset(HALF_EDGE / 2.0), color, &StrokeStyle::new(HALF_EDGE));
}
