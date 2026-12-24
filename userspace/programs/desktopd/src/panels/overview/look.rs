// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the overview draws and reads itself: the edges around the desktops'
//! tiles and the plate that makes one more, the things that the screen reader
//! names and presses, and the layer that hears the pointer for all of them,
//! as which thing lies where is the model's to say.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dukui::access::{Action, Node, Role, State};
use dukui::layout::{Point, Rect, RoundedRect, Size};
use dukui::render::{Painter, StrokeStyle};
use dukui::style::{Color, Scheme, Token};
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Direction, Event, EventCx, Handled, LayoutCx, PaintCx,
    PointerButton, PointerEvent, PointerPhase, UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement, Text};

use super::super::views::parts::dot;
use crate::overview::{At, Button, Input};

/// How long a dash of the plate's edge is, and the gap after it.
const DASH: f64 = 4.0;
const DASH_GAP: f64 = 3.0;

/// How far the plus reaches from the plate's middle.
const PLUS: f64 = 9.0;

fn white(share: f32) -> Color {
    Color::rgb8(255, 255, 255).with_alpha(share)
}

/// The blue of the desktop that shows, while another is chosen.
fn present_edge() -> Color {
    Color::rgb8(121, 190, 255)
}

/// What lies under or around a tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Decor {
    /// The thin edge of a tile, outside the picture that covers it.
    Edge,
    /// The edge of the desktop that shows, while another is chosen.
    Present,
    /// The dashed plate with a plus that makes one more.
    Plate,
}

/// `decor` filling its box.
pub(super) fn decor<C: Commands>(decor: Decor) -> Element<C> {
    <Decorated as Widget<C>>::element_with(decor, Vec::<Element<C>>::new())
}

struct Decorated(Decor);

impl<C: Commands> Widget<C> for Decorated {
    type Element = Decor;

    fn build(element: &Decor, _cx: &mut BuildCx<'_>) -> Self {
        Decorated(*element)
    }

    fn update(&mut self, element: &Decor, cx: &mut UpdateCx<'_>) {
        if self.0 != *element {
            self.0 = *element;
            cx.repaint();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(room.max)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let contrast = cx.scheme() == Scheme::HighContrast;
        let text = cx.color(Token::Text);
        match self.0 {
            Decor::Edge | Decor::Present => {
                let (color, wide) = match (contrast, self.0) {
                    (true, Decor::Present) => (text, 3.0),
                    (true, _) => (text, 1.0),
                    (false, Decor::Present) => (present_edge(), 2.0),
                    (false, _) => (white(0.3), 1.0),
                };
                let line = RoundedRect::new(bounds.inset(wide / 2.0), 3.0);
                painter.stroke(&line, color, &StrokeStyle::new(wide));
            }
            Decor::Plate => {
                if !contrast {
                    painter.fill(&RoundedRect::new(bounds, 3.0), white(0.06));
                }
                let edge = if contrast { text } else { white(0.4) };
                dashed(painter, bounds.inset(0.5), edge);
                let ink = if contrast { text } else { white(1.0) };
                let middle = bounds.center();
                let bar = |width: f64, height: f64| {
                    let corner = Point::new(middle.x - width / 2.0, middle.y - height / 2.0);
                    Rect::new(corner, Size::new(width, height))
                };
                painter.fill(&bar(2.0 * PLUS, 2.0), ink);
                painter.fill(&bar(2.0, 2.0 * PLUS), ink);
            }
        }
    }

    fn event(&mut self, _cx: &mut EventCx<'_, C>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}

/// A dashed line along the sides of `rect`.
fn dashed(painter: &mut Painter<'_>, rect: Rect, color: Color) {
    let pitch = DASH + DASH_GAP;
    let mut left = rect.left();
    while left < rect.right() {
        let width = DASH.min(rect.right() - left);
        for top in [rect.top(), rect.bottom() - 1.0] {
            painter.fill(&Rect::new(Point::new(left, top), Size::new(width, 1.0)), color);
        }
        left += pitch;
    }
    let mut top = rect.top();
    while top < rect.bottom() {
        let height = DASH.min(rect.bottom() - top);
        for left in [rect.left(), rect.right() - 1.0] {
            painter.fill(&Rect::new(Point::new(left, top), Size::new(1.0, height)), color);
        }
        top += pitch;
    }
}

/// How a thing is read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Kind {
    /// A window or a desktop: its place in its list from 1, of how many, and
    /// whether it is chosen.
    Listed(usize, usize, bool),
    /// A button.
    Button,
    /// The round button that closes a window or a desktop.
    Dot,
}

/// Something that the screen reader names and presses.
#[derive(Clone, Debug)]
pub(super) struct Item<C> {
    pub name: Text,
    pub kind: Kind,
    pub press: C,
}

/// `item` with `content` on it.
pub(super) fn item<C: Commands>(item: Item<C>, content: Element<C>) -> Element<C> {
    Itemized::element_with(item, [content]).read_as_one()
}

struct Itemized<C>(Item<C>);

impl<C: Commands> Widget<C> for Itemized<C> {
    type Element = Item<C>;

    fn build(element: &Item<C>, _cx: &mut BuildCx<'_>) -> Self {
        Itemized(element.clone())
    }

    fn update(&mut self, element: &Item<C>, cx: &mut UpdateCx<'_>) {
        if self.0.kind != element.kind {
            cx.repaint();
        }
        cx.accessibility_changed();
        self.0 = element.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(cx.layout_child(0, room));
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        if self.0.kind == Kind::Dot {
            dot(cx, painter, cx.bounds(), false);
        }
        cx.paint_child(0, painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        match event {
            Event::Action(Action::Default) => {
                cx.send(self.0.press.clone());
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut Node) {
        node.set_name(self.0.name.clone());
        node.add_action(Action::Default);
        match self.0.kind {
            Kind::Listed(at, of, chosen) => {
                node.set_role(Role::ListItem);
                node.set_position(at, of);
                if chosen {
                    node.set_state(State::Selected);
                }
            }
            Kind::Button | Kind::Dot => node.set_role(Role::Button),
        }
    }
}

/// What the pointer did, for the model.
pub(super) type Pointing<C> = fn(Input) -> C;

/// `child`, whose pointer events the model has.
pub(super) fn pointed<C: Commands>(
    send: Pointing<C>,
    mirrored: Arc<AtomicBool>,
    child: Element<C>,
) -> Element<C> {
    <Pointed<C> as Widget<C>>::element_with((send, mirrored), [child])
}

struct Pointed<C> {
    send: Pointing<C>,
    /// Where it says whether the row is read from the right, which a menu's
    /// words go by.
    mirrored: Arc<AtomicBool>,
    width: f64,
}

impl<C: Commands> Pointed<C> {
    fn input(&self, pointer: &PointerEvent, direction: Direction) -> Option<Input> {
        let screen = pointer.position();
        let mirrored = direction == Direction::RightToLeft;
        let row = Point::new(if mirrored { self.width - screen.x } else { screen.x }, screen.y);
        let at = At { screen, row };
        let button = match pointer.button() {
            Some(PointerButton::Secondary) => Button::Secondary,
            Some(PointerButton::Middle) => Button::Middle,
            _ => Button::Primary,
        };
        Some(match pointer.phase() {
            PointerPhase::Down => Input::Down(at, button),
            PointerPhase::Enter | PointerPhase::Move => Input::Move(at),
            PointerPhase::Up => Input::Up(at),
            PointerPhase::Leave | PointerPhase::Cancel => Input::Canceled,
            _ => return None,
        })
    }
}

impl<C: Commands> Widget<C> for Pointed<C> {
    type Element = (Pointing<C>, Arc<AtomicBool>);

    fn build((send, mirrored): &Self::Element, _cx: &mut BuildCx<'_>) -> Self {
        Pointed { send: *send, mirrored: Arc::clone(mirrored), width: 0.0 }
    }

    fn update(&mut self, (send, mirrored): &Self::Element, _cx: &mut UpdateCx<'_>) {
        self.send = *send;
        self.mirrored = Arc::clone(mirrored);
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(cx.layout_child(0, room));
        cx.place_child(0, Point::new(0.0, 0.0));
        self.width = size.width;
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let right_to_left = cx.direction() == Direction::RightToLeft;
        self.mirrored.store(right_to_left, Ordering::Relaxed);
        cx.paint_child(0, painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        let Event::Pointer(pointer) = event else { return Handled::No };
        match self.input(pointer, cx.direction()) {
            Some(input) => {
                cx.send((self.send)(input));
                Handled::Yes
            }
            None => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
