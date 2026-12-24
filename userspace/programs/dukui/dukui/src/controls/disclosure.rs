// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `disclosure(title, open, make, || self.details())`: the spec's "Show
//! details" with its chevron (section 12 of the design).
//!
//! Like a toggle, it shows the `open` it is given and keeps none of its
//! own: a press, Space or Enter sends the command `make` gives for the
//! other value, and the view that follows shows what the state holds. The
//! closure that makes the details is called only while `open` is true, so
//! a view never describes what nobody can see. The title is the words the
//! person reads now, "Show details" while closed and "Hide details" while
//! open. For the screen reader the header is a button with the expanded
//! or the collapsed state, and it offers Expand and Collapse.

use std::any::Any;
use std::rc::Rc;
use std::sync::Arc;

use dukui_render::geometry::{Path, Point, Rect, Size};
use dukui_render::glyph::Antialias;
use dukui_render::stroke::{Cap, Join, StrokeStyle};
use dukui_text::{Laid, TextStyle};
use dukui_tokens::Token;

use super::look::{Shown, Touch, from_start, same_act};
use crate::access::{self, Action, Role, State};
use crate::command::{Commands, SetsValue, Uses};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind};
use crate::layout::{Arrangement, arrange};
use crate::render::Painter;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, LayoutCx, PaintCx,
    UpdateCx,
};
use crate::window_tree::env::{Direction, Env};

/// The width of the chevron's place, and the room between it and the title.
const CHEVRON: f64 = 10.0;
const GAP: f64 = 6.0;

/// Room between the header and the details under it.
const BELOW: f64 = 6.0;

/// A header of `title` that shows `open`, and the details under it while
/// they show: `make` gives the command that sets the value, which a press
/// sends with the other one. A component passes its method as
/// `|| self.details()`.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn disclosure<C, G>(
    title: impl Into<Text>,
    open: bool,
    make: impl Fn(bool) -> G,
    details: impl FnOnce() -> Element<C>,
) -> Element<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<bool>,
{
    let shown = make(open);
    let other = shown.clone().with_value(!open);
    debug_assert!(
        other == make(!open),
        "the `make` of the disclosure for {shown:?} does more than place its argument in the \
         command's value field: it must make the same command for either value"
    );
    let header_kind =
        HeaderKind { title: title.into(), open, change: Act::new(Rc::new(other), C::route()) };
    let header = Element::new(Kind::Widget(Rc::new(header_kind)), Vec::new(), false);
    let content = open.then(details);
    arrange(Arrangement::Col, std::iter::once(header).chain(content)).spacing(BELOW)
}

#[derive(Clone)]
struct HeaderKind {
    title: Text,
    open: bool,
    /// The command with the other value, which a press sends.
    change: Act,
}

impl ElementKind for HeaderKind {
    fn name(&self) -> &'static str {
        "disclosure"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.change)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(HeaderWidget::new(self.clone(), cx.env))
    }
}

struct HeaderWidget {
    kind: HeaderKind,
    shown: Shown,
    touch: Touch,
    text: Option<Arc<Laid>>,
}

impl HeaderWidget {
    fn new(kind: HeaderKind, env: &Env) -> HeaderWidget {
        let shown = Shown::of(env, &kind.change);
        HeaderWidget { kind, shown, touch: Touch::default(), text: None }
    }
}

impl AnyWidget for HeaderWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<HeaderKind>() else { return };
        let (title, open) = (self.kind.title.clone(), self.kind.open);
        let acted = !same_act(&kind.change, &self.kind.change);
        let (available, reason) = (self.shown.available, self.shown.reason.clone());
        self.kind = kind.clone();
        self.shown = Shown::of(cx.env, &self.kind.change);
        if title != self.kind.title {
            cx.relayout();
            cx.accessibility_changed();
        } else if open != self.kind.open || available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        } else if acted || reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let words = cx.env().text(&self.kind.title);
        let available =
            room.max.width.is_finite().then(|| (room.max.width - CHEVRON - GAP).max(0.0));
        let laid = cx.line(&words, &TextStyle::body(), available);
        let row = cx.token_size("control-size.row");
        let size = Size::new(CHEVRON + GAP + laid.size().width, laid.size().height.max(row));
        self.text = Some(laid);
        room.fit(size)
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let direction = cx.direction();
        let ink = match (self.shown.available, self.touch.hovered) {
            (false, _) => Token::Muted,
            (true, true) => Token::LinkHover,
            (true, false) => Token::Link,
        };
        let color = cx.ink(ink);
        let left = from_start(bounds, direction, 0.0, CHEVRON);
        paint_chevron(
            painter,
            Rect::new(Point::new(left, bounds.top()), Size::new(CHEVRON, bounds.height())),
            self.kind.open,
            direction,
            color,
            &StrokeStyle::new(1.5).cap(Cap::Round).join(Join::Round),
        );
        let Some(laid) = &self.text else { return };
        let size = laid.size();
        let x = from_start(bounds, direction, CHEVRON + GAP, size.width);
        let top = bounds.top() + ((bounds.height() - size.height) / 2.0).round();
        laid.paint(painter, Point::new(x, top), color, Antialias::Gray);
        if self.touch.hovered && self.shown.available {
            let line =
                Rect::new(Point::new(x, top + size.height - 1.0), Size::new(size.width, 1.0));
            painter.fill(&line, color);
        }
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        let flips = match event {
            Event::Action(Action::Expand) => !self.kind.open,
            Event::Action(Action::Collapse) => self.kind.open,
            _ => {
                let Some(touched) = self.touch.event(event, cx.size()) else { return Handled::No };
                if touched.changed {
                    cx.repaint();
                }
                touched.activated
            }
        };
        if flips && self.shown.available {
            cx.send_edit(self.kind.change.clone());
        }
        Handled::Yes
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Button);
        node.set_name(self.kind.title.clone());
        node.show_name();
        if self.kind.open {
            node.set_state(State::Expanded);
            node.add_action(Action::Collapse);
        } else {
            node.set_state(State::Collapsed);
            node.add_action(Action::Expand);
        }
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => node.add_action(Action::Default),
        }
    }
}

/// The chevron in `place`: pointing toward the end of a line while closed
/// (the way the title reads on), down while `open`.
fn paint_chevron(
    painter: &mut Painter<'_>,
    place: Rect,
    open: bool,
    direction: Direction,
    color: dukui_render::color::Color,
    stroke: &StrokeStyle,
) {
    let center = place.center();
    let mut path = Path::new();
    if open {
        path.move_to(Point::new(center.x - 3.5, center.y - 2.0));
        path.line_to(Point::new(center.x, center.y + 2.0));
        path.line_to(Point::new(center.x + 3.5, center.y - 2.0));
    } else {
        let (tip, tail) = match direction {
            Direction::LeftToRight => (2.0, -2.0),
            Direction::RightToLeft => (-2.0, 2.0),
        };
        path.move_to(Point::new(center.x + tail, center.y - 3.5));
        path.line_to(Point::new(center.x + tip, center.y));
        path.line_to(Point::new(center.x + tail, center.y + 3.5));
    }
    painter.stroke(&path, color, stroke);
}

#[cfg(all(test, feature = "testing"))]
mod tests;

#[cfg(all(test, feature = "testing"))]
mod golden;
