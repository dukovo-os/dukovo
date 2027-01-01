// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tooltips, popovers and hover cards (section 20.2 of the design): what
//! `.tooltip`, `.popover`, `.hover_card` and `popover_button` set on an
//! element, and the bubble that draws their content on a surface.
//!
//! The elements only describe what to show. The window tree reports the
//! popover of an element as a surface of the element (`window_tree::surfaces`),
//! and the host shows a tooltip or a hover card after the rests the mockup's
//! sheet 14 sets (`host::tips`). Every one is drawn in a [`Bubble`], which
//! holds the content, the ground and the arrow. When a bubble draws on the
//! wrong ground, compare its [`Ground`] with the one the host asked for.

use std::any::Any;
use std::fmt;
use std::rc::Rc;

use dukui_render::color::Color;
use dukui_render::geometry::{Path, Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use crate::access::{self, Role};
use crate::command::SetsValue;
use crate::controls::look::two_stops;
use crate::controls::{Toggle, toggle};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, Node};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Handled, LayoutCx, PaintCx,
    PopupEvent, UpdateCx,
};
use crate::window_tree::floating::paint_shadow;
use crate::{Commands, Uses};

mod tip;

#[cfg(test)]
mod tip_tests;

pub use tip::{TeachingTip, teaching_tip};

/// The widest a bubble is, in logical pixels.
const WIDEST: f64 = 360.0;

/// Room between a bubble's edge and its content: across and down.
const TIP_ROOM: (f64, f64) = (11.0, 4.0);
const PANEL_ROOM: (f64, f64) = (12.0, 12.0);

/// How far the arrow reaches out of a bubble, and how wide its base is.
const ARROW: f64 = 6.0;
const ARROW_BASE: f64 = 12.0;

/// How much of the accent tints a teaching tip's ground, which keeps its
/// words and links at 4.5:1.
pub(crate) const TINT: f32 = 0.16;

/// The corner radius of a bubble.
const RADIUS: f64 = 5.0;

/// The panel `.popover(..)` shows while it is open.
#[derive(Clone)]
pub(crate) struct Popover {
    /// What it shows, as the method built it.
    pub(crate) content: Rc<Node>,
    /// The command a dismissal sends: `make(false)`.
    pub(crate) dismiss: Act,
    /// The side of the element it prefers.
    pub(crate) placement: Edge,
    /// Whether an arrow points at the element.
    pub(crate) arrow: bool,
    /// Whether it takes the keyboard, and a press outside closes it.
    pub(crate) grab: bool,
    /// The color of its edge.
    pub(crate) edge: Token,
    /// The part of the element it is against, from the element's corner, for
    /// the sheet of a window's title.
    pub(crate) at: Option<Rect>,
    /// The title and words of a teaching tip, which the screen reader
    /// hears as it appears.
    pub(crate) hint: Option<(Text, Text)>,
}

impl Popover {
    /// A popover of `content`, below its element with an arrow, which takes
    /// the keyboard and whose dismissal sends `dismiss`.
    pub(crate) fn new(content: Rc<Node>, dismiss: Act) -> Popover {
        let (placement, edge) = (Edge::Bottom, Token::Control);
        let (at, hint) = (None, None);
        Popover { content, dismiss, placement, arrow: true, grab: true, edge, at, hint }
    }

    /// The popover of `content` while `open` is true, whose dismissal
    /// sends `make(false)`, and none while it is not: `content` is called
    /// only then.
    pub(crate) fn shown<C: Uses<G>, G: Commands>(
        open: bool,
        make: impl Fn(bool) -> G,
        content: impl FnOnce() -> Element<C>,
    ) -> Option<Popover> {
        open.then(|| Popover::new(content().node, Act::new(Rc::new(make(false)), C::route())))
    }
}

impl PartialEq for Popover {
    fn eq(&self, other: &Popover) -> bool {
        Rc::ptr_eq(&self.content, &other.content)
            && self.dismiss.command.same(&*other.dismiss.command)
            && self.placement == other.placement
            && self.arrow == other.arrow
            && self.grab == other.grab
            && self.edge == other.edge
            && self.at == other.at
            && self.hint == other.hint
    }
}

impl fmt::Debug for Popover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Popover")
            .field("dismiss", &self.dismiss.command.id())
            .field("placement", &self.placement)
            .field("arrow", &self.arrow)
            .field("grab", &self.grab)
            .field("edge", &self.edge)
            .field("at", &self.at)
            .finish_non_exhaustive()
    }
}

/// The card `.hover_card(..)` shows.
#[derive(Clone)]
pub(crate) struct HoverCard {
    /// What it shows.
    pub(crate) content: Rc<Node>,
}

impl HoverCard {
    /// A card of `content`.
    pub(crate) fn new(content: Rc<Node>) -> HoverCard {
        HoverCard { content }
    }
}

impl PartialEq for HoverCard {
    fn eq(&self, other: &HoverCard) -> bool {
        Rc::ptr_eq(&self.content, &other.content)
    }
}

impl fmt::Debug for HoverCard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HoverCard").finish_non_exhaustive()
    }
}

/// A button with a popover, as `popover_button(open, make, content)`
/// makes it.
pub struct PopoverButton<C, G> {
    toggle: Toggle<C, G>,
    popover: Option<Popover>,
}

/// Shows a button with a popover that is up while `open` is true. A press flips it, and the
/// dismissal of the popover sends `make(false)`.
///
/// A component passes its method as `|| self.content()`.
#[track_caller]
pub fn popover_button<C, G>(
    open: bool,
    make: impl Fn(bool) -> G,
    content: impl FnOnce() -> Element<C>,
) -> PopoverButton<C, G>
where
    C: Uses<G>,
    G: Commands + SetsValue<bool>,
{
    let toggle = toggle(open, &make).opener();
    PopoverButton { toggle, popover: Popover::shown(open, make, content) }
}

impl<C, G: Commands> PopoverButton<C, G> {
    /// Shows `element` in the button in place of the label, which stays
    /// the button's name.
    #[must_use]
    pub fn content(self, element: impl IntoElement<C>) -> PopoverButton<C, G> {
        PopoverButton { toggle: self.toggle.content(element), popover: self.popover }
    }
}

impl<C: Uses<G>, G: Commands> IntoElement<C> for PopoverButton<C, G> {
    fn into_element(self) -> Element<C> {
        self.toggle.into_element().modified(|m| m.popover = self.popover.map(Box::new))
    }
}

/// The ground a bubble is drawn on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Ground {
    /// The tooltip's: the tip tokens.
    Tip,
    /// A hover card's: the tip tokens, with room for controls.
    Card,
    /// A popover's: the menu's ground, with an arrow on the side that
    /// faces the element when it has one, and its edge in `edge`. A
    /// teaching tip's is tinted.
    Panel { toward: Option<Edge>, edge: Token, hint: bool },
    /// That of the sheet of a window's title: the popover's, as wide as its
    /// content, which keeps its own room to the edge.
    Sheet,
}

/// `content` in a bubble on `ground`.
pub(crate) fn bubble(ground: Ground, content: Rc<Node>) -> Rc<Node> {
    let children = vec![Element::<()>::from_rc(content)];
    Element::<()>::new(Kind::Widget(Rc::new(Bubble { ground })), children, false).node
}

/// Whether `content`, a surface's, is a popover's bubble.
pub(crate) fn is_panel(content: &Node) -> bool {
    let Kind::Widget(kind) = &content.kind else { return false };
    let kind: &dyn Any = kind.as_ref();
    kind.downcast_ref::<Bubble>()
        .is_some_and(|bubble| matches!(bubble.ground, Ground::Panel { .. } | Ground::Sheet))
}

/// `anchor` grown by `gap` on the sides a popup that prefers `edge` is
/// placed beyond: the gap is in the anchor, not in an offset, which the
/// window server would not turn over when it flips the popup.
pub(crate) fn with_gap(anchor: Rect, edge: Edge, gap: f64) -> Rect {
    match edge {
        Edge::Left | Edge::Right => Rect::new(
            Point::new(anchor.left() - gap, anchor.top()),
            Size::new(anchor.width() + 2.0 * gap, anchor.height()),
        ),
        _ => Rect::new(
            Point::new(anchor.left(), anchor.top() - gap),
            Size::new(anchor.width(), anchor.height() + 2.0 * gap),
        ),
    }
}

/// Which side of a popover faces its element when it prefers `placement`:
/// below the element, the arrow is on the popover's top.
pub(crate) fn facing(placement: Edge) -> Edge {
    match placement {
        Edge::Top | Edge::TopLeft | Edge::TopRight => Edge::Bottom,
        Edge::Left => Edge::Right,
        Edge::Right => Edge::Left,
        _ => Edge::Top,
    }
}

#[derive(Clone, PartialEq)]
struct Bubble {
    ground: Ground,
}

impl ElementKind for Bubble {
    fn name(&self) -> &'static str {
        "bubble"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(BubbleWidget { bubble: self.clone(), placed: None, aim: None })
    }
}

struct BubbleWidget {
    bubble: Bubble,
    /// The side of its element the window server placed the bubble's
    /// surface on, once it said.
    placed: Option<Edge>,
    /// Where along that side the middle of the element is, once the window
    /// server said.
    aim: Option<i32>,
}

impl BubbleWidget {
    /// The side the arrow is on, if it has one: the side that faces the
    /// element from where the bubble is, which the screen's edge may have
    /// flipped from the side asked for.
    fn arrow(&self) -> Option<Edge> {
        match self.bubble.ground {
            Ground::Panel { toward, .. } => toward.map(|asked| self.placed.map_or(asked, facing)),
            _ => None,
        }
    }

    /// How far the arrow takes the bubble's room on each side: left, top,
    /// right, bottom.
    fn reach(&self) -> (f64, f64, f64, f64) {
        match self.arrow() {
            Some(Edge::Top) => (0.0, ARROW, 0.0, 0.0),
            Some(Edge::Bottom) => (0.0, 0.0, 0.0, ARROW),
            Some(Edge::Left) => (ARROW, 0.0, 0.0, 0.0),
            Some(Edge::Right) => (0.0, 0.0, ARROW, 0.0),
            _ => (0.0, 0.0, 0.0, 0.0),
        }
    }

    fn room(&self) -> (f64, f64) {
        match self.bubble.ground {
            Ground::Tip => TIP_ROOM,
            Ground::Sheet => (0.0, 0.0),
            _ => PANEL_ROOM,
        }
    }
}

impl AnyWidget for BubbleWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(bubble) = element.downcast_ref::<Bubble>() else { return };
        if *bubble != self.bubble {
            self.bubble = bubble.clone();
            cx.relayout();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let (across, down) = self.room();
        let (left, top, right, bottom) = self.reach();
        let (extra_x, extra_y) = (2.0 * across + left + right, 2.0 * down + top + bottom);
        if cx.len() == 0 {
            return room.fit(Size::new(extra_x, extra_y));
        }
        let widest = match self.bubble.ground {
            Ground::Sheet => room.max.width,
            _ => room.max.width.min(WIDEST),
        };
        let inner = Size::new((widest - extra_x).max(0.0), (room.max.height - extra_y).max(0.0));
        let child = cx.measure(0, Constraints::loose(inner));
        cx.place(0, Point::new(across + left, down + top), child);
        room.fit(Size::new(child.width + extra_x, child.height + extra_y))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let (left, top, right, bottom) = self.reach();
        let body = Rect::new(
            Point::new(bounds.left() + left, bounds.top() + top),
            Size::new(
                (bounds.width() - left - right).max(0.0),
                (bounds.height() - top - bottom).max(0.0),
            ),
        );
        let shape = RoundedRect::new(body, RADIUS);
        let edge = RoundedRect::new(body.inset(0.5), RADIUS);
        let line = StrokeStyle::new(1.0);
        paint_shadow(cx, painter, body, RADIUS);
        match self.bubble.ground {
            Ground::Tip | Ground::Card => {
                let fill = two_stops(
                    &body,
                    cx.color_named("tooltip.fill.1"),
                    cx.color_named("tooltip.fill.2"),
                );
                painter.fill(&shape, fill);
                painter.stroke(&edge, cx.color(Token::Control), &line);
            }
            Ground::Panel { .. } | Ground::Sheet => {
                let (color, hint) = match self.bubble.ground {
                    Ground::Panel { edge, hint, .. } => (edge, hint),
                    _ => (Token::Control, false),
                };
                let (pane, color) = (cx.color(Token::Pane), cx.color(color));
                let ground =
                    if hint { Color::mix(pane, cx.color(Token::Accent), TINT) } else { pane };
                painter.fill(&shape, ground);
                painter.stroke(&edge, color, &line);
                if let Some(side) = self.arrow() {
                    let along = self.aim.map(f64::from);
                    let tip = arrow_at(bounds, body, side, along);
                    paint_arrow(painter, body, (side, tip), (ground, color));
                }
            }
        }
        cx.paint_children(painter);
    }

    fn region(&self) -> bool {
        matches!(self.bubble.ground, Ground::Panel { hint: true, .. })
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Popup(PopupEvent::Placed(side)) => {
                if self.placed != Some(*side) {
                    self.placed = Some(*side);
                    // A flip turns the arrow to the opposite side, which
                    // takes the same room, so the bubble keeps its size and
                    // its content moves over to the arrow's other side.
                    cx.relayout();
                }
            }
            Event::Popup(PopupEvent::Aimed(aim)) => {
                if self.aim != Some(*aim) {
                    self.aim = Some(*aim);
                    cx.repaint();
                }
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(match self.bubble.ground {
            Ground::Panel { .. } | Ground::Sheet => Role::Dialog,
            Ground::Tip | Ground::Card => Role::Tooltip,
        });
    }
}

/// Where the middle of the arrow is on `side` of `body`, as a coordinate
/// along that side: `aim` from the edge of the bubble's `bounds`, held clear
/// of the body's corners, or the body's middle without one.
fn arrow_at(bounds: Rect, body: Rect, side: Edge, aim: Option<f64>) -> f64 {
    let (middle, edge, from, to) = match side {
        Edge::Left | Edge::Right => (body.center().y, bounds.top(), body.top(), body.bottom()),
        _ => (body.center().x, bounds.left(), body.left(), body.right()),
    };
    let clear = RADIUS + ARROW_BASE / 2.0;
    let (from, to) = (from + clear, to - clear);
    match aim {
        Some(aim) if from <= to => (edge + aim).clamp(from, to),
        _ => middle,
    }
}

/// Draws the arrow on `side` of `body`, with its middle `along` that side,
/// on `ground` with an edge of `color`.
fn paint_arrow(
    painter: &mut Painter<'_>,
    body: Rect,
    (side, along): (Edge, f64),
    (ground, color): (Color, Color),
) {
    let half = ARROW_BASE / 2.0;
    let middle = Point::new(along, along);
    let (base_a, base_b, tip) = match side {
        Edge::Top => (
            Point::new(middle.x - half, body.top()),
            Point::new(middle.x + half, body.top()),
            Point::new(middle.x, body.top() - ARROW),
        ),
        Edge::Bottom => (
            Point::new(middle.x - half, body.bottom()),
            Point::new(middle.x + half, body.bottom()),
            Point::new(middle.x, body.bottom() + ARROW),
        ),
        Edge::Left => (
            Point::new(body.left(), middle.y - half),
            Point::new(body.left(), middle.y + half),
            Point::new(body.left() - ARROW, middle.y),
        ),
        _ => (
            Point::new(body.right(), middle.y - half),
            Point::new(body.right(), middle.y + half),
            Point::new(body.right() + ARROW, middle.y),
        ),
    };
    let mut path = Path::new();
    path.move_to(base_a);
    path.line_to(tip);
    path.line_to(base_b);
    painter.fill(
        &{
            let mut filled = path.clone();
            filled.close();
            filled
        },
        ground,
    );
    painter.stroke(&path, color, &StrokeStyle::new(1.0));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrow_points_where_it_is_aimed_and_stays_clear_of_the_corners() {
        let bounds = Rect::new(Point::new(0.0, 0.0), Size::new(360.0, 206.0));
        let body = Rect::new(Point::new(0.0, ARROW), Size::new(360.0, 200.0));
        assert_eq!(arrow_at(bounds, body, Edge::Top, None), 180.0);
        assert_eq!(arrow_at(bounds, body, Edge::Top, Some(24.0)), 24.0);
        assert_eq!(arrow_at(bounds, body, Edge::Top, Some(1.0)), 11.0);
        assert_eq!(arrow_at(bounds, body, Edge::Top, Some(900.0)), 349.0);
        assert_eq!(arrow_at(bounds, body, Edge::Left, Some(40.0)), 40.0);
    }
}
