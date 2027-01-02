// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pane [`picture_compare`](super::picture_compare) shows its pictures
//! in: they are laid over each other from one corner at one scale, which
//! [`Layers`] works out, and shown as [`How`] says. A line that does not
//! move, or a drag that moves the pictures in its place, is looked for in
//! the widget's `event`.

use std::any::Any;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Point, Rect, Size};
use dukui_render::painter::Mask;
use dukui_tokens::Token;

use super::difference::Marks;
use crate::access::{self, Action, Role};
use crate::controls::look::Shown;
use crate::element::{Act, ElementKind};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyPhase, LayoutCx,
    PaintCx, PointerButton, PointerPhase, UpdateCx,
};
use crate::window_tree::env::Direction;
use crate::{Text, format};

/// How strongly the new picture shows under what differs, which the color of
/// that is chosen for (`picture.differs`).
const QUIET: f32 = 0.3;

/// How far an arrow moves the line, and how far Page Up and Down or an
/// arrow with Shift do.
const STEP: f64 = 0.01;
const LEAP: f64 = 0.1;

/// How far from the line, on the screen, a drag takes it while the pictures
/// are zoomed, where a drag elsewhere moves them.
const GRIP: f64 = 12.0;

/// How the layers of a pane show.
#[derive(Clone)]
pub(super) enum How {
    Plain,
    /// The first up to a line at this part of the width, the second after it.
    Split(f64, Rc<dyn Fn(f64) -> Act>),
    /// The first faint, with what differs painted over it where it is known.
    Quiet(Option<Marks>),
}

impl How {
    /// Whether it shows what `other` does.
    fn shows(&self, other: &How) -> bool {
        match (self, other) {
            (How::Plain, How::Plain) | (How::Quiet(None), How::Quiet(None)) => true,
            (How::Split(at, _), How::Split(other, _)) => at == other,
            (How::Quiet(Some(marks)), How::Quiet(Some(other))) => {
                marks.image.is_clone_of(&other.image)
            }
            _ => false,
        }
    }
}

/// Pictures laid over each other from one corner at one scale.
#[derive(Clone)]
pub(super) struct Layers {
    /// The room that holds both pictures, in their pixels.
    natural: Size,
    /// Each child's size in its pixels.
    sizes: Vec<Size>,
    how: How,
    /// The line's command for the place it is at, which says whether it can
    /// be moved.
    shown: Option<Act>,
    /// How many times as large as it is laid out the pane shows, by which
    /// the line and its grip are smaller to stay as wide as they are.
    zoom: f64,
}

impl Layers {
    /// Lays out pictures of `sizes` from one corner of the room `natural`.
    pub(super) fn new(natural: Size, sizes: Vec<Size>, how: How, zoom: f64) -> Layers {
        let shown = match &how {
            How::Split(at, send) => Some(send(*at)),
            How::Plain | How::Quiet(_) => None,
        };
        Layers { natural, sizes, how, shown, zoom: zoom.max(1.0) }
    }
}

impl ElementKind for Layers {
    fn name(&self) -> &'static str {
        "picture_layers"
    }

    fn command(&self) -> Option<&Act> {
        self.shown.as_ref()
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let shown = self.shown.as_ref().map(|act| Shown::of(cx.env, act));
        Box::new(LayersWidget { kind: self.clone(), shown, over: Rect::default(), held: false })
    }
}

struct LayersWidget {
    kind: Layers,
    shown: Option<Shown>,
    /// Where the room of both pictures is, in the widget, which the line
    /// crosses.
    over: Rect,
    /// Whether a drag has the line.
    held: bool,
}

impl LayersWidget {
    /// Where the line is across, from the left, in a widget `width` wide.
    fn line(at: f64, width: f64, direction: Direction) -> f64 {
        match direction {
            Direction::LeftToRight => at * width,
            Direction::RightToLeft => (1.0 - at) * width,
        }
    }

    /// Why the line cannot be moved, if it cannot.
    fn refusal(&self) -> Option<&Text> {
        self.shown.as_ref().filter(|shown| !shown.available)?.reason.as_ref()
    }

    fn send(&self, cx: &mut EventCx<'_>, next: f64) {
        if let How::Split(at, send) = &self.kind.how {
            let next = next.clamp(0.0, 1.0);
            if next != *at {
                cx.send(send(next));
            }
        }
    }
}

impl AnyWidget for LayersWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<Layers>() else { return };
        if kind.natural != self.kind.natural || kind.sizes != self.kind.sizes {
            cx.relayout();
        }
        let was = std::mem::replace(&mut self.kind, kind.clone());
        let refused = self.refusal().cloned();
        self.shown = kind.shown.as_ref().map(|act| Shown::of(cx.env, act));
        if !was.how.shows(&kind.how) || was.zoom != kind.zoom || refused.as_ref() != self.refusal()
        {
            cx.repaint();
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let natural = self.kind.natural;
        // Never larger than its pixels, which a zoom is for.
        let scale = (room.max.width / natural.width).min(room.max.height / natural.height).min(1.0);
        let over = Size::new(natural.width * scale, natural.height * scale);
        let whole = room.fit(Size::new(room.max.width, room.max.height));
        let corner =
            Point::new((whole.width - over.width) / 2.0, (whole.height - over.height) / 2.0);
        self.over = Rect::new(corner, over);
        for (child, size) in self.kind.sizes.iter().enumerate().take(cx.len()) {
            let shown = Size::new(size.width * scale, size.height * scale);
            let shown = cx.measure(child, Constraints { min: shown, max: shown });
            // Both have their first pixel in the same place, as they were
            // compared, also where the window's start is on the right.
            let start = match cx.direction() {
                Direction::LeftToRight => corner.x,
                Direction::RightToLeft => corner.x + over.width - shown.width,
            };
            cx.place(child, Point::new(start, corner.y), shown);
        }
        whole
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let over = Rect::new(
            Point::new(bounds.left() + self.over.left(), bounds.top() + self.over.top()),
            self.over.size,
        );
        match &self.kind.how {
            How::Plain => cx.paint_children(painter),
            How::Quiet(marks) => {
                painter.opacity(QUIET, |painter| cx.paint_children(painter));
                if let Some(marks) = marks {
                    let scale = over.width() / self.kind.natural.width;
                    let covers = Size::new(marks.covers.width * scale, marks.covers.height * scale);
                    let place = Rect::new(over.origin, covers);
                    let mask = Mask::image(&marks.image, place);
                    painter.layer(1.0, Some(mask), |painter| {
                        painter.fill(&place, cx.color_named("picture.differs"));
                    });
                }
            }
            How::Split(at, _) => {
                let line = over.left() + Self::line(*at, over.width(), cx.direction());
                let left = Rect::new(over.origin, Size::new(line - over.left(), over.height()));
                let right = Rect::new(
                    Point::new(line, over.top()),
                    Size::new(over.right() - line, over.height()),
                );
                let (old, new) = match cx.direction() {
                    Direction::LeftToRight => (left, right),
                    Direction::RightToLeft => (right, left),
                };
                painter.clip(&old, |painter| cx.paint_child(0, painter));
                painter.clip(&new, |painter| cx.paint_child(1, painter));
                // The line, dark around light so that any picture shows it.
                let bar = |width: f64| {
                    let width = width / self.kind.zoom;
                    Rect::new(
                        Point::new(line - width / 2.0, over.top()),
                        Size::new(width, over.height()),
                    )
                };
                if cx.ringed() {
                    painter.fill(&bar(8.0), cx.color_named("focus"));
                }
                painter.fill(&bar(4.0), cx.color(Token::Background));
                painter.fill(&bar(2.0), cx.color(Token::Accent));
            }
        }
    }

    fn focus(&self) -> Focus {
        let moves = matches!(self.kind.how, How::Split(..)) && self.refusal().is_none();
        if moves { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let How::Split(at, _) = self.kind.how else { return Handled::No };
        if self.refusal().is_some() {
            return Handled::No;
        }
        let (left, width) = (self.over.left(), self.over.width().max(1.0));
        match event {
            Event::Pointer(pointer) => {
                let x = pointer.position().x - left;
                match pointer.phase() {
                    PointerPhase::Down => {
                        let far = (x - Self::line(at, width, cx.direction())).abs();
                        self.held = pointer.button() == Some(PointerButton::Primary)
                            && (self.kind.zoom <= 1.0 || far * self.kind.zoom <= GRIP);
                    }
                    PointerPhase::Move | PointerPhase::Enter => {}
                    _ => {
                        return if std::mem::take(&mut self.held) {
                            Handled::Yes
                        } else {
                            Handled::No
                        };
                    }
                }
                if !self.held {
                    return Handled::No;
                }
                let across = x / width;
                self.send(cx, Self::line(across, 1.0, cx.direction()));
            }
            Event::Key(key) if key.phase() != KeyPhase::Up => {
                let held = key.modifiers();
                if held.control || held.alt || held.logo {
                    return Handled::No;
                }
                let step = if held.shift { LEAP } else { STEP };
                let onward = match cx.direction() {
                    Direction::LeftToRight => 1.0,
                    Direction::RightToLeft => -1.0,
                };
                let next = match key.key() {
                    Key::Named(Named::Right) => at + onward * step,
                    Key::Named(Named::Left) => at - onward * step,
                    Key::Named(Named::Up) => at + step,
                    Key::Named(Named::Down) => at - step,
                    Key::Named(Named::PageUp) => at + LEAP,
                    Key::Named(Named::PageDown) => at - LEAP,
                    Key::Named(Named::Home) => 0.0,
                    Key::Named(Named::End) => 1.0,
                    _ => return Handled::No,
                };
                self.send(cx, next);
            }
            Event::Action(Action::Increment) => self.send(cx, at + LEAP),
            Event::Action(Action::Decrement) => self.send(cx, at - LEAP),
            Event::Action(Action::SetValue(wanted)) if wanted.is_finite() => {
                self.send(cx, *wanted);
            }
            _ => return Handled::No,
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let How::Split(at, _) = self.kind.how else { return };
        node.set_role(Role::Slider);
        node.set_name(Text::message("dukui-compare-line"));
        node.set_value(at, 0.0..=1.0);
        node.set_value_text(format::percent(at));
        if let Some(reason) = self.refusal() {
            node.set_disabled(reason.clone());
            return;
        }
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
        node.add_action(Action::SetValue(at));
    }
}
