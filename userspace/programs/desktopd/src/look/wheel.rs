// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! An element that answers the wheel: `up` for each notch away from the
//! person, `down` for each toward them.

use dukui::access::Node;
use dukui::layout::{Point, Size};
use dukui::render::Painter;
use dukui::widget::{
    AccessCx, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx, UpdateCx, Widget,
};
use dukui::{Commands, Element, IntoElement};

/// How far a touchpad scrolls for one notch.
const NOTCH: f64 = 40.0;

#[derive(Clone, Debug, PartialEq)]
struct Wheel<C> {
    up: C,
    down: C,
}

/// `child`, which sends `up` or `down` for the wheel over it.
pub fn wheel<C: Commands>(child: impl IntoElement<C>, up: C, down: C) -> Element<C> {
    Turned::element_with(Wheel { up, down }, [child.into_element()])
}

struct Turned<C> {
    wheel: Wheel<C>,
    /// What a touchpad scrolled toward the next notch.
    part: f64,
}

impl<C: Commands> Widget<C> for Turned<C> {
    type Element = Wheel<C>;

    fn build(element: &Wheel<C>, _cx: &mut BuildCx<'_>) -> Self {
        Turned { wheel: element.clone(), part: 0.0 }
    }

    fn update(&mut self, element: &Wheel<C>, _cx: &mut UpdateCx<'_>) {
        self.wheel = element.clone();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = cx.layout_child(0, room);
        cx.place_child(0, Point::new(0.0, 0.0));
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_child(0, painter);
    }

    fn event(&mut self, cx: &mut EventCx<'_, C>, event: &Event) -> Handled {
        let Event::Scroll(scroll) = event else { return Handled::No };
        let by = scroll.delta().y;
        let notches = if scroll.precise() {
            self.part += by;
            let whole = (self.part / NOTCH).trunc();
            self.part -= whole * NOTCH;
            whole
        } else if by == 0.0 {
            0.0
        } else {
            by.signum()
        };
        let command = if notches < 0.0 { &self.wheel.up } else { &self.wheel.down };
        // A few at once at the most.
        for _ in 0..(notches.abs() as u8).min(10) {
            cx.send(command.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, _node: &mut Node) {}
}
