// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A color as the chooser shows it: a small box of the very color, unlike a
//! [`swatch`](crate::swatch), which keeps a color apart from its ground. A
//! check pattern is behind what lets something through. One that sends a
//! command is a button, and a row of those is one stop of Tab's, with the
//! arrows between them.

use std::any::Any;
use std::rc::Rc;

use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::hue::name;
use super::panel::{WellCmd, act};
use super::{code, said};
use crate::Text;
use crate::access::{self, Action, Role, State};
use crate::controls::look::Touch;
use crate::element::{Element, ElementKind, Kind};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};

/// The side of a chip in a row, and the gap between two.
const SIDE: f64 = 20.0;
const GAP: f64 = 3.0;

/// The size of the one that shows the color chosen.
const SHOWN: Size = Size::new(33.0, 24.0);

/// The side of a square of the check pattern.
const CHECK: f64 = 5.0;

/// A chip's corners.
const CORNER: f64 = 3.0;

#[derive(Clone, PartialEq)]
struct Chip {
    color: Color,
    /// Whether a press sends the color.
    pressed: bool,
    /// Whether it is the color the chooser holds.
    chosen: bool,
    size: Size,
}

/// The color chosen, which nothing presses.
pub(super) fn shown<C>(color: Color) -> Element<C> {
    let chip = Chip { color, pressed: false, chosen: false, size: SHOWN };
    Element::new(Kind::Widget(Rc::new(chip)), Vec::new(), false)
}

/// A row, or as many as it takes, of a button for each of `colors`, called
/// `name`: the one that is `chosen` is marked.
pub(super) fn chips<C>(colors: &[Color], chosen: Color, name: Text) -> Element<C> {
    let size = Size::new(SIDE, SIDE);
    let chip = |&color: &Color| {
        let chip = Chip { color, pressed: true, chosen: color == chosen, size };
        Element::new(Kind::Widget(Rc::new(chip)), Vec::new(), false)
    };
    let chips = colors.iter().map(chip).collect();
    Element::new(Kind::Widget(Rc::new(Chips { name })), chips, true)
}

impl ElementKind for Chip {
    fn name(&self) -> &'static str {
        "color_chip"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ChipWidget { chip: self.clone(), touch: Touch::default() })
    }
}

struct ChipWidget {
    chip: Chip,
    touch: Touch,
}

impl AnyWidget for ChipWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(chip) = element.downcast_ref::<Chip>() else { return };
        if *chip != self.chip {
            if chip.size != self.chip.size {
                cx.relayout();
            }
            self.chip = chip.clone();
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(self.chip.size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        paint_color(cx, painter, bounds, self.chip.color);
        let line = match (self.chip.chosen, self.touch.hovered) {
            (true, _) => Some((Token::Text, 2.0)),
            (false, true) => Some((Token::Accent, 2.0)),
            (false, false) => None,
        };
        if let Some((token, width)) = line {
            let edge = RoundedRect::new(bounds.inset(width / 2.0), CORNER - width / 2.0);
            painter.stroke(&edge, cx.color(token), &StrokeStyle::new(width));
        }
        if cx.ringed() {
            let ring = RoundedRect::new(bounds.inset(-1.0), CORNER + 1.0);
            painter.stroke(&ring, cx.color(Token::Focus), &StrokeStyle::new(2.0));
        }
    }

    fn focus(&self) -> Focus {
        if self.chip.pressed { Focus::Stop } else { Focus::None }
    }

    fn selected(&self) -> bool {
        self.chip.chosen
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if !self.chip.pressed {
            return Handled::No;
        }
        let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
        if touched.changed {
            cx.repaint();
        }
        if touched.activated {
            cx.send(act(WellCmd::Pick(self.chip.color)));
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_name(name(self.chip.color));
        if self.chip.pressed {
            node.set_role(Role::Button);
            node.set_description(code::write(self.chip.color));
            node.add_action(Action::Default);
            if self.chip.chosen {
                node.set_state(State::Selected);
            }
        } else {
            node.set_role(Role::Image);
            node.set_name(said(self.chip.color));
        }
    }
}

/// Draws `color` in `bounds`, over a check pattern where it lets something
/// through, with an edge that shows it on a ground of the same color.
pub(super) fn paint_color(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, color: Color) {
    let outline = RoundedRect::new(bounds, CORNER);
    if color.alpha() < 1.0 {
        painter.clip(&outline, |painter| paint_checks(painter, bounds));
    }
    painter.fill(&outline, color);
    let edge = if cx.high_contrast() {
        cx.color(Token::Text)
    } else {
        cx.color(Token::Text).with_alpha(0.35)
    };
    let inner = RoundedRect::new(bounds.inset(0.5), CORNER - 0.5);
    painter.stroke(&inner, edge, &StrokeStyle::new(1.0));
}

/// The check pattern behind a color that lets something through, the same
/// in every scheme, as a picture's is.
pub(super) fn paint_checks(painter: &mut Painter<'_>, bounds: Rect) {
    painter.fill(&bounds, Color::rgb8(0xF2, 0xF2, 0xF2));
    let gray = Color::rgb8(0xB4, 0xB4, 0xB4);
    let count = |length: f64| (length / CHECK).ceil().max(0.0) as usize;
    for down in 0..count(bounds.height()) {
        for across in (down % 2..count(bounds.width())).step_by(2) {
            let corner = Point::new(
                bounds.left() + across as f64 * CHECK,
                bounds.top() + down as f64 * CHECK,
            );
            painter.fill(&Rect::new(corner, Size::new(CHECK, CHECK)), gray);
        }
    }
}

#[derive(Clone, PartialEq)]
struct Chips {
    name: Text,
}

impl ElementKind for Chips {
    fn name(&self) -> &'static str {
        "color_chips"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(self.clone())
    }
}

impl AnyWidget for Chips {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(chips) = element.downcast_ref::<Chips>() else { return };
        if chips != self {
            *self = chips.clone();
            cx.accessibility_changed();
        }
        cx.relayout();
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let in_a_line = (((room.max.width + GAP) / (SIDE + GAP)).floor() as usize).max(1);
        let size = Size::new(SIDE, SIDE);
        for index in 0..cx.len() {
            cx.measure(index, Constraints::tight(size));
            let (line, place) = (index / in_a_line, index % in_a_line);
            let corner = Point::new(place as f64 * (SIDE + GAP), line as f64 * (SIDE + GAP));
            cx.place(index, corner, size);
        }
        let lines = cx.len().div_ceil(in_a_line);
        let across = cx.len().min(in_a_line);
        let length = |count: usize| (count as f64 * (SIDE + GAP) - GAP).max(0.0);
        room.fit(Size::new(length(across), length(lines)))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn focus(&self) -> Focus {
        Focus::Group
    }

    fn event(&mut self, _cx: &mut EventCx<'_>, _event: &Event) -> Handled {
        Handled::No
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.set_name(self.name.clone());
    }
}
