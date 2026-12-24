// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the person drags the taskbar by, unless it is locked: its inner
//! edge for its size, and any empty part of it for its place.

use dukui::access::Node;
use dukui::layout::{Point, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, LayoutCx, PaintCx,
    PointerButton, PointerEvent, PointerPhase, UpdateCx, Widget,
};
use dukui::{Commands, CursorShape, Element};
use settings_file::desktop::Edge;

use super::super::lay;

/// How near the inner edge a press takes hold of it, in points.
const NEAR: f64 = 4.0;

/// How far the pointer goes before an empty part or the inner edge is
/// dragged, in points: a press that only slips changes nothing.
const SLIPS: f64 = 8.0;

/// What a drag of the bar says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pull {
    /// Its inner edge is dragged: the bar is to be this much wider than it
    /// was as the edge was taken hold of, in points.
    Size(f64),
    /// The pointer is there, in points from the bar's corner.
    To(Point),
    /// It was let go.
    Drop,
    /// The drag came to nothing.
    Cancel,
}

/// What of the bar can be dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    /// The edge of the screen that it lies at.
    pub edge: Edge,
    /// Whether its inner edge can.
    pub sizes: bool,
    /// Whether an empty part of it can.
    pub moves: bool,
    /// How long a point of the screen is in it.
    pub point: f64,
}

/// `bar`, of which the person drags what `grip` allows, for `make` to make
/// commands of.
pub fn grip<C: Commands>(grip: Grip, bar: Element<C>, make: fn(Pull) -> C) -> Element<C> {
    Gripped::element_with((grip, make), [bar])
}

/// What the person has hold of.
#[derive(Clone, Copy)]
enum Hold {
    /// The inner edge: how far from the outer one the press was and the bar
    /// was wide then, and whether it was dragged yet. A bar is not always as
    /// wide as its size says, so a drag counts from the width it had.
    Edge { from: f64, wide: f64, dragged: bool },
    /// An empty part, at this place, and whether it was dragged yet.
    Part(Point, bool),
}

/// The widget half.
struct Gripped<C> {
    grip: Grip,
    make: fn(Pull) -> C,
    size: Size,
    hold: Option<Hold>,
}

impl<C: Commands> Gripped<C> {
    /// How far `at` is from the bar's outer edge.
    fn depth(&self, at: Point) -> f64 {
        match self.grip.edge {
            Edge::Bottom => self.size.height / self.grip.point - at.y,
            Edge::Top => at.y,
            Edge::Left => at.x,
            Edge::Right => self.size.width / self.grip.point - at.x,
        }
    }

    /// How wide the bar is from its outer edge to its inner one, in points.
    fn wide(&self) -> f64 {
        let across = if self.grip.edge.is_side() { self.size.width } else { self.size.height };
        across / self.grip.point
    }

    /// Whether `at` is near enough to the inner edge to take hold of it.
    fn is_near(&self, at: Point) -> bool {
        self.grip.sizes && self.depth(at) >= self.wide() - NEAR
    }

    fn pointer(&mut self, cx: &mut EventCx<'_, C>, pointer: &PointerEvent) -> Handled {
        let place = pointer.position();
        let at = Point::new(place.x / self.grip.point, place.y / self.grip.point);
        let primary = pointer.button().is_none_or(|button| button == PointerButton::Primary);
        match (pointer.phase(), self.hold) {
            (PointerPhase::Down, None) if primary => {
                self.hold = if self.is_near(at) {
                    Some(Hold::Edge { from: self.depth(at), wide: self.wide(), dragged: false })
                } else {
                    self.grip.moves.then_some(Hold::Part(at, false))
                };
                if self.hold.is_some() { Handled::Yes } else { Handled::No }
            }
            (PointerPhase::Enter | PointerPhase::Move, None) => {
                if self.is_near(at) {
                    self.point_at_edge(cx);
                }
                Handled::No
            }
            (PointerPhase::Move, Some(Hold::Edge { from, wide, dragged })) => {
                self.point_at_edge(cx);
                let depth = self.depth(at);
                if dragged || (depth - from).abs() > SLIPS {
                    self.hold = Some(Hold::Edge { from, wide, dragged: true });
                    cx.send((self.make)(Pull::Size(depth - wide)));
                }
                Handled::Yes
            }
            (PointerPhase::Move, Some(Hold::Part(from, dragged))) => {
                if dragged || (at.x - from.x).hypot(at.y - from.y) > SLIPS {
                    self.hold = Some(Hold::Part(from, true));
                    cx.send((self.make)(Pull::To(at)));
                }
                Handled::Yes
            }
            (PointerPhase::Up, Some(_)) => {
                self.hold = None;
                cx.send((self.make)(Pull::Drop));
                Handled::Yes
            }
            (PointerPhase::Cancel, Some(_)) => {
                self.hold = None;
                cx.send((self.make)(Pull::Cancel));
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn point_at_edge(&self, cx: &mut EventCx<'_, C>) {
        let side = self.grip.edge.is_side();
        cx.set_cursor(if side { CursorShape::ColumnResize } else { CursorShape::RowResize });
    }
}

impl<C: Commands> Widget<C> for Gripped<C> {
    type Element = (Grip, fn(Pull) -> C);

    fn build(element: &Self::Element, _cx: &mut BuildCx<'_>) -> Self {
        let (grip, make) = *element;
        Gripped { grip, make, size: Size::new(0.0, 0.0), hold: None }
    }

    fn update(&mut self, element: &Self::Element, _cx: &mut UpdateCx<'_>) {
        (self.grip, self.make) = *element;
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.size = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        self.size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        lay::reads(cx.direction() == Direction::RightToLeft);
        cx.paint_child(0, painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
