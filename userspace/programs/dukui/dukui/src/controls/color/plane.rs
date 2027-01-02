// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The field of a color chooser: every saturation and brightness of one hue,
//! with a ring at the color. White is at its start and the pure color at its
//! end, black along its foot.
//!
//! The ring goes with the pointer that is held on the field, also outside
//! it. The arrows move it by a hundredth, and by ten with Shift; the reader
//! has a slider for each of the two.

use std::any::Any;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::color::{Color, ColorSpace};
use dukui_render::geometry::{Circle, Point, Rect, RoundedRect, Size};
use dukui_render::gradient::Gradient;
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::hue::{Shade, name};
use super::panel::{WellCmd, act};
use crate::Text;
use crate::access::{self, Action, Role};
use crate::element::{Element, ElementKind, Kind};
use crate::format;
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx,
};
use crate::window_tree::env::Direction;

/// The field's height, in logical pixels.
const HEIGHT: f64 = 128.0;

/// The corners of the field and of the bars under it.
pub(super) const CORNER: f64 = 3.0;

/// The ring's radius to the middle of its light line, and that line.
const RING: f64 = 5.5;
const LINE: f64 = 2.0;

/// How far an arrow moves the ring, and how far with Shift.
const STEP: f64 = 0.01;
const LEAP: f64 = 0.1;

/// The keys of the two sliders that the reader has for the field.
const SATURATION: u64 = 0;
const BRIGHTNESS: u64 = 1;

#[derive(Clone, PartialEq)]
struct Plane {
    shade: Shade,
}

/// The field at `shade`.
pub(super) fn plane<C>(shade: Shade) -> Element<C> {
    Element::new(Kind::Widget(Rc::new(Plane { shade })), Vec::new(), false)
}

impl ElementKind for Plane {
    fn name(&self) -> &'static str {
        "color_plane"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(PlaneWidget { shade: self.shade, held: false })
    }
}

struct PlaneWidget {
    shade: Shade,
    /// Whether the pointer that pressed it still holds the ring.
    held: bool,
}

/// `at` steps of a hundredth, so that a hundred steps are the whole way.
fn on_steps(at: f64) -> f64 {
    ((at / STEP).round() * STEP).clamp(0.0, 1.0)
}

impl PlaneWidget {
    /// Sends the ring to `saturation` and `brightness`, unless it is there.
    fn go_to(&mut self, cx: &mut EventCx<'_>, saturation: f64, brightness: f64) -> bool {
        let shade = Shade {
            saturation: saturation.clamp(0.0, 1.0),
            brightness: brightness.clamp(0.0, 1.0),
            ..self.shade
        };
        if shade == self.shade {
            return false;
        }
        self.shade = shade;
        cx.send(act(WellCmd::Field(shade.saturation, shade.brightness)));
        cx.repaint();
        cx.accessibility_changed();
        true
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        match pointer.phase() {
            PointerPhase::Down => self.held = true,
            PointerPhase::Up | PointerPhase::Cancel | PointerPhase::Leave => self.held = false,
            _ => {}
        }
        if self.held {
            let (size, at) = (cx.size(), pointer.position());
            let share = |along: f64, length: f64| if length > 0.0 { along / length } else { 0.0 };
            let across = share(at.x, size.width);
            let across = match cx.direction() {
                Direction::LeftToRight => across,
                Direction::RightToLeft => 1.0 - across,
            };
            self.go_to(cx, across, 1.0 - share(at.y, size.height));
        }
        Handled::Yes
    }

    fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        if !pressed || held.control || held.alt || held.logo {
            return Handled::No;
        }
        let by = if held.shift { LEAP } else { STEP };
        let Shade { saturation, brightness, .. } = self.shade;
        let Key::Named(named) = key.key() else { return Handled::No };
        let (saturation, brightness) = match named {
            Named::Left | Named::Right if key.is_forward(cx.direction()) => {
                (on_steps(saturation + by), brightness)
            }
            Named::Left | Named::Right => (on_steps(saturation - by), brightness),
            Named::Up => (saturation, on_steps(brightness + by)),
            Named::Down => (saturation, on_steps(brightness - by)),
            Named::PageUp => (saturation, on_steps(brightness + LEAP)),
            Named::PageDown => (saturation, on_steps(brightness - LEAP)),
            Named::Home => (0.0, brightness),
            Named::End => (1.0, brightness),
            _ => return Handled::No,
        };
        if self.go_to(cx, saturation, brightness) {
            cx.announce(self.said());
        }
        Handled::Yes
    }

    fn act(&mut self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        let Shade { saturation, brightness, .. } = self.shade;
        let now = if cx.part() == Some(BRIGHTNESS) { brightness } else { saturation };
        let wanted = match action {
            Action::Increment => on_steps(now + STEP),
            Action::Decrement => on_steps(now - STEP),
            Action::SetValue(percent) if percent.is_finite() => percent / 100.0,
            _ => return Handled::No,
        };
        if cx.part() == Some(BRIGHTNESS) {
            self.go_to(cx, saturation, wanted);
        } else {
            self.go_to(cx, wanted, brightness);
        }
        Handled::Yes
    }

    /// The color the ring is at, and where that is.
    fn said(&self) -> Text {
        Text::message("dukui-color-field-said")
            .arg("color", name(self.shade.color()))
            .arg("saturation", format::percent(self.shade.saturation))
            .arg("brightness", format::percent(self.shade.brightness))
    }
}

impl AnyWidget for PlaneWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(plane) = element.downcast_ref::<Plane>() else { return };
        if plane.shade != self.shade {
            self.shade = plane.shade;
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(room.max.width, HEIGHT))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let mirrored = cx.direction() == Direction::RightToLeft;
        let (start, end) = if mirrored {
            (bounds.right(), bounds.left())
        } else {
            (bounds.left(), bounds.right())
        };
        // The colors end under the middle of the edge's line, so that none
        // of them shows outside it at the corners.
        let outline = RoundedRect::new(bounds.inset(0.5), CORNER - 0.5);
        let white = Color::rgb8(255, 255, 255);
        let across = Gradient::linear(
            Point::new(start, 0.0),
            Point::new(end, 0.0),
            [(0.0, white), (1.0, self.shade.pure())],
        );
        let black = Color::rgb8(0, 0, 0);
        let down = Gradient::linear(
            Point::new(0.0, bounds.top()),
            Point::new(0.0, bounds.bottom()),
            [(0.0, black.with_alpha(0.0)), (1.0, black)],
        );
        painter.fill(&outline, across.interpolate(ColorSpace::Srgb));
        painter.fill(&outline, down.interpolate(ColorSpace::Srgb));
        let line = if cx.high_contrast() { Token::Text } else { Token::Border };
        painter.stroke(&outline, cx.color(line), &StrokeStyle::new(1.0));
        let ring = Point::new(
            start + (end - start) * self.shade.saturation,
            bounds.bottom() - bounds.height() * self.shade.brightness,
        );
        paint_ring(painter, ring, Shade { alpha: 1.0, ..self.shade }.color());
        if cx.ringed() {
            painter.stroke(
                &RoundedRect::new(bounds.inset(-2.0), CORNER + 2.0),
                cx.color(Token::Focus),
                &StrokeStyle::new(2.0),
            );
        }
    }

    fn focus(&self) -> Focus {
        Focus::Stop
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) => self.key(cx, key),
            Event::Action(action) => self.act(cx, action),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.set_name(Text::message("dukui-color-field"));
        node.set_value_text(self.said());
        let bounds = cx.bounds();
        let halves = [
            (SATURATION, "dukui-color-saturation", self.shade.saturation, bounds.top()),
            (BRIGHTNESS, "dukui-color-brightness", self.shade.brightness, bounds.center().y),
        ];
        for (key, words, value, top) in halves {
            let mut part = access::Node::default();
            part.set_role(Role::Slider);
            part.set_name(Text::message(words));
            part.set_value(value * 100.0, 0.0..=100.0);
            part.set_value_text(format::percent(value));
            part.add_action(Action::Increment);
            part.add_action(Action::Decrement);
            part.add_action(Action::SetValue(value * 100.0));
            // Each has its half of the field, which a finger can find.
            let place = Rect::new(
                Point::new(bounds.left(), top),
                Size::new(bounds.width(), bounds.height() / 2.0),
            );
            node.add_part(key, place, part);
        }
    }
}

/// Draws the ring at `at`, filled with `color`: a light line between two
/// dark ones, which shows on every color.
fn paint_ring(painter: &mut Painter<'_>, at: Point, color: Color) {
    let dark = Color::rgb8(0, 0, 0).with_alpha(0.7);
    painter.fill(&Circle::new(at, RING), color);
    painter.stroke(&Circle::new(at, RING), dark, &StrokeStyle::new(LINE + 2.0));
    painter.stroke(&Circle::new(at, RING), Color::rgb8(255, 255, 255), &StrokeStyle::new(LINE));
}
