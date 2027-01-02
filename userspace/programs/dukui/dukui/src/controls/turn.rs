// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The round button with a triangle that turns a pager's page and moves a
//! shelf on: a plate, so that it shows on a picture as well.
//!
//! It holds no command. A press on it goes on to the widget it is a child
//! of, which finds the child it came up through (`EventCx::via_child`) and
//! moves ([`is_press`]). It takes no focus: what holds it moves with the
//! arrow keys, which the screen reader says with the button. When a press does nothing, see that the widget around it looks at
//! what comes up from its children.

use std::any::Any;
use std::rc::Rc;

use dukui_render::geometry::{Circle, Path, Point, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::look::{Face, Touch};
use crate::access::{self, Action, Role};
use crate::element::{Element, ElementKind, Kind};
use crate::render::Painter;
use crate::style::Color;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Handled, LayoutCx, PaintCx,
    PointerButton, PointerPhase, UpdateCx,
};
use crate::window_tree::env::Direction;

/// How wide and tall the button is, in logical pixels.
pub(crate) const SIDE: f64 = 28.0;

/// Which way one leads, along the reading direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Turn {
    Back,
    On,
}

/// The button that leads `turn`.
pub(crate) fn turn_button<C>(turn: Turn) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(TurnKind { turn })), Vec::new(), false)
}

/// Whether `event`, which came up from such a button, presses it.
pub(crate) fn is_press(event: &Event) -> bool {
    match event {
        Event::Action(action) => *action == Action::Default,
        Event::Pointer(pointer) => {
            pointer.phase() == PointerPhase::Up && pointer.button() == Some(PointerButton::Primary)
        }
        _ => false,
    }
}

struct TurnKind {
    turn: Turn,
}

impl ElementKind for TurnKind {
    fn name(&self) -> &'static str {
        "turn_button"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(TurnWidget { turn: self.turn, touch: Touch::default(), points_right: true })
    }
}

struct TurnWidget {
    turn: Turn,
    touch: Touch,
    /// Whether it leads to the right, as the arrow key of that side does.
    points_right: bool,
}

impl AnyWidget for TurnWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<TurnKind>() else { return };
        if kind.turn != self.turn {
            self.turn = kind.turn;
            cx.relayout();
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.points_right = (self.turn == Turn::On) == (cx.direction() == Direction::LeftToRight);
        room.fit(Size::new(SIDE, SIDE))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let center = cx.bounds().center();
        let ink = cx.color(Token::Text);
        // Whole, as words of a card may be right under it.
        let fill = cx.color_named("plate.fill").with_alpha(1.0);
        let lit = match self.touch.face() {
            Face::Pressed => 0.24,
            Face::Hover => 0.12,
            _ => 0.0,
        };
        let line = if cx.high_contrast() { 2.0 } else { 1.0 };
        let round = |inset: f64| Circle::new(center, SIDE / 2.0 - inset);
        painter.fill(&round(line / 2.0), Color::mix(fill, ink, lit));
        painter.stroke(&round(line / 2.0), cx.color_named("plate.border"), &StrokeStyle::new(line));
        let toward = if self.points_right { 1.0 } else { -1.0 };
        let mut triangle = Path::new();
        triangle.move_to(Point::new(center.x - 3.0 * toward, center.y - 5.5));
        triangle.line_to(Point::new(center.x + 6.0 * toward, center.y));
        triangle.line_to(Point::new(center.x - 3.0 * toward, center.y + 5.5));
        triangle.close();
        painter.fill(&triangle, ink);
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated { Handled::No } else { Handled::Yes }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(Text::message(match self.turn {
            Turn::Back => "dukui-turn-back",
            Turn::On => "dukui-turn-on",
        }));
        node.set_shortcut(if self.points_right { "Right" } else { "Left" }.to_owned());
        node.add_action(Action::Default);
    }
}
