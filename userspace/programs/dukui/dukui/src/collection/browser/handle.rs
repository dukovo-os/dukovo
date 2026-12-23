// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The handle at a column's end, as a split's (`layout/split.rs`): the 1 px
//! line in an 8 px grab strip, which takes the focus and moves 16 px with
//! the arrows. A drag moves it live, and a double press puts the column
//! back to its `.width(..)`.

use std::any::Any;
use std::rc::Rc;

use dukui_platform::{CursorShape, Key, Named};
use dukui_render::geometry::{Circle, Point, Rect, RoundedRect, Size};
use dukui_render::stroke::StrokeStyle;
use dukui_tokens::Token;

use super::{GRAB, LINE, LINE_IN_GRAB, Shared, Spec, WIDEST};
use crate::access::{self, Action, Role};
use crate::element::ElementKind;
use crate::text::Text;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Direction, Event, EventCx, Focus, Handled, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx,
};

/// How far the arrow keys move a handle.
const KEY_STEP: f64 = 16.0;

/// The longest between two presses that make a double press, in
/// microseconds.
const DOUBLE_PRESS: u64 = 500_000;

/// The handle at the end of the column at `index`.
#[derive(Clone)]
pub(super) struct HandleKind {
    pub(super) shared: Rc<Shared>,
    pub(super) specs: Rc<[Spec]>,
    pub(super) index: usize,
}

impl ElementKind for HandleKind {
    fn name(&self) -> &'static str {
        "browser_handle"
    }

    fn build(&self, _cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(HandleWidget { kind: self.clone(), hot: false, grab: None, last_press: None })
    }
}

/// A drag of the handle, from the press that began it.
#[derive(Clone, Copy)]
struct Grab {
    /// Where in the strip, along the reading direction, the pointer took
    /// hold.
    along: f64,
    /// The column's width then.
    from: f64,
    /// Whether the drag has changed it.
    moved: bool,
}

struct HandleWidget {
    kind: HandleKind,
    hot: bool,
    /// While the button is down.
    grab: Option<Grab>,
    /// When the last press was, for a double press.
    last_press: Option<u64>,
}

impl HandleWidget {
    fn spec(&self) -> &Spec {
        &self.kind.specs[self.kind.index]
    }

    /// The column's width in the last layout.
    fn width(&self) -> f64 {
        self.kind.shared.state.borrow().laid.get(self.kind.index).copied().unwrap_or(0.0)
    }

    /// The narrowest the handle makes its column now: the last column goes
    /// no narrower than the room left to it.
    fn least(&self) -> f64 {
        let last = self.kind.index + 1 == self.kind.specs.len();
        let fill = if last { self.kind.shared.state.borrow().fill } else { 0.0 };
        self.spec().least.max(fill)
    }

    /// Chooses `width` for the column, as near as it goes. Returns whether
    /// that changes the width it has.
    fn choose(&self, cx: &mut EventCx<'_>, width: f64) -> bool {
        let least = self.least();
        let width = width.clamp(least, WIDEST.max(least));
        if !width.is_finite() || (width - self.width()).abs() < f64::EPSILON {
            return false;
        }
        self.kind.shared.state.borrow_mut().chosen.insert(self.spec().key.clone(), width);
        cx.relayout();
        cx.accessibility_changed();
        true
    }

    /// Tells the app the width the column has been given.
    fn tell(&self, cx: &mut EventCx<'_>, width: f64) {
        if let Some(resized) = &self.spec().resized {
            cx.send(resized(width));
        }
    }

    /// Chooses `width` at once, as a key or the screen reader does: the
    /// column's end is shown where it went, and the app is told.
    fn set(&self, cx: &mut EventCx<'_>, width: f64) {
        if self.choose(cx, width) {
            let mut state = self.kind.shared.state.borrow_mut();
            state.moved = Some(self.kind.index);
            let chosen = state.chosen.get(&self.spec().key).copied();
            drop(state);
            if let Some(width) = chosen {
                self.tell(cx, width);
            }
        }
    }

    /// Puts the column back to its `.width(..)`.
    fn reset(&self, cx: &mut EventCx<'_>) {
        let was = self.width();
        let spec = self.spec();
        if self.kind.shared.state.borrow_mut().chosen.remove(&spec.key).is_none() {
            return;
        }
        cx.relayout();
        cx.accessibility_changed();
        let width = spec.width.max(self.least());
        if (width - was).abs() >= f64::EPSILON {
            self.tell(cx, width);
        }
    }

    fn press(&mut self, cx: &mut EventCx<'_>, along: f64, time: u64) {
        let double = self.last_press.is_some_and(|at| time.saturating_sub(at) <= DOUBLE_PRESS);
        self.last_press = (!double).then_some(time);
        if double {
            self.reset(cx);
            return;
        }
        self.grab = Some(Grab { along, from: self.width(), moved: false });
        let mut state = self.kind.shared.state.borrow_mut();
        state.held = Some((self.spec().key.clone(), state.total()));
    }

    /// Ends a drag, and tells the app where it left the column.
    fn release(&mut self, cx: &mut EventCx<'_>) {
        let Some(grab) = self.grab.take() else { return };
        self.kind.shared.state.borrow_mut().held = None;
        cx.relayout();
        if !grab.moved {
            return;
        }
        // A press that dragged is no half of a double press.
        self.last_press = None;
        let chosen = self.kind.shared.state.borrow().chosen.get(&self.spec().key).copied();
        if let Some(width) = chosen.filter(|width| (width - grab.from).abs() >= f64::EPSILON) {
            self.tell(cx, width);
        }
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let along = match cx.direction() {
            Direction::LeftToRight => pointer.position().x,
            Direction::RightToLeft => GRAB - pointer.position().x,
        };
        let was = (self.hot, self.grab.is_some());
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => {
                self.hot = true;
                cx.set_cursor(CursorShape::ColumnResize);
                if let Some(grab) = self.grab
                    && (along - grab.along).abs() >= f64::EPSILON
                    && self.choose(cx, self.width() + along - grab.along)
                {
                    self.grab = Some(Grab { moved: true, ..grab });
                }
            }
            PointerPhase::Down => {
                self.hot = true;
                self.press(cx, along, pointer.time());
            }
            PointerPhase::Up => self.release(cx),
            PointerPhase::Leave | PointerPhase::Cancel => {
                self.hot = false;
                self.release(cx);
            }
            PointerPhase::Scroll | PointerPhase::PenGesture => {}
        }
        if was != (self.hot, self.grab.is_some()) {
            cx.repaint();
        }
        Handled::Yes
    }

    fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        if !pressed || held.control || held.alt || held.logo {
            return Handled::No;
        }
        let forward = match cx.direction() {
            Direction::LeftToRight => Named::Right,
            Direction::RightToLeft => Named::Left,
        };
        let Key::Named(named @ (Named::Left | Named::Right)) = key.key() else {
            return Handled::No;
        };
        let step = if *named == forward { KEY_STEP } else { -KEY_STEP };
        self.set(cx, self.width() + step);
        Handled::Yes
    }

    fn act(&mut self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        match action {
            Action::Increment => self.set(cx, self.width() + KEY_STEP),
            Action::Decrement => self.set(cx, self.width() - KEY_STEP),
            Action::SetValue(width) => self.set(cx, *width),
            _ => return Handled::No,
        }
        Handled::Yes
    }

    /// The line within the strip `bounds`: near its middle, but for the
    /// last column's, whose strip ends where the column does.
    fn line(&self, bounds: Rect, direction: Direction) -> Rect {
        let last = self.kind.index + 1 == self.kind.specs.len();
        let along = if last { GRAB - LINE } else { LINE_IN_GRAB };
        let left = match direction {
            Direction::LeftToRight => bounds.left() + along,
            Direction::RightToLeft => bounds.right() - along - LINE,
        };
        Rect::new(Point::new(left, bounds.top()), Size::new(LINE, bounds.height()))
    }
}

impl AnyWidget for HandleWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        if let Some(kind) = element.downcast_ref::<HandleKind>() {
            if kind.specs != self.kind.specs || kind.index != self.kind.index {
                cx.accessibility_changed();
                cx.repaint();
            }
            self.kind = kind.clone();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        room.fit(Size::new(GRAB, room.max.height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut crate::render::Painter<'_>) {
        let bounds = cx.bounds();
        let line = self.line(bounds, cx.direction());
        let held = self.grab.is_some();
        let lit = held || self.hot;
        if lit {
            let (fill, edge) = if held {
                ("button.pressed.1", "button.pressed.border")
            } else {
                ("button.hover.1", "button.hover.border")
            };
            let strip = Rect::new(
                Point::new(bounds.left() + 0.5, bounds.top()),
                Size::new(GRAB - 1.0, bounds.height()),
            );
            painter.fill(&strip, cx.color_named(fill));
            painter.stroke(&strip, cx.color_named(edge), &StrokeStyle::new(1.0));
        }
        painter.fill(&line, cx.color(Token::Border));
        if lit || cx.ringed() {
            // Dots on the strip say it can be moved without relying on
            // color.
            let middle = bounds.top() + bounds.height() / 2.0;
            let x = bounds.left() + GRAB / 2.0;
            for step in [-6.0, 0.0, 6.0] {
                painter
                    .fill(&Circle::new(Point::new(x, middle + step), 1.0), cx.color(Token::Muted));
            }
        }
        if cx.ringed() {
            // Inside the strip, as the browser clips what is past its edge.
            let ring = Rect::new(
                Point::new(bounds.left() + 1.0, bounds.top() + 1.0),
                Size::new(GRAB - 2.0, (bounds.height() - 2.0).max(0.0)),
            );
            painter.stroke(
                &RoundedRect::new(ring, 2.0),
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

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let (width, least) = (self.width(), self.least());
        let name = match &self.spec().label {
            Some(label) => Text::message("dukui-column-resize").arg("column", label.clone()),
            None => {
                Text::message("dukui-column-resize-numbered").arg("number", self.kind.index + 1)
            }
        };
        node.set_role(Role::Separator);
        node.set_name(name);
        node.set_value(width, least..=WIDEST.max(width));
        node.add_action(Action::Increment);
        node.add_action(Action::Decrement);
        node.add_action(Action::SetValue(width));
    }
}
