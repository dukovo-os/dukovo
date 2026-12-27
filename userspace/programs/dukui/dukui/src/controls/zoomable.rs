// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `zoomable(content, &view, make)`: content that the person looks at more
//! closely, as a picture, a map or a page of a document (section 11.6).
//!
//! It shows its content whole in its room, and larger as `view` says, a
//! [`Transform`] the component keeps: the default is the content as it fits.
//! Ctrl with the wheel zooms about the pointer, a double press zooms to the
//! place pressed or back, and the standard Zoom In, Zoom Out and Actual Size
//! zoom about the middle while the keyboard is in it. While the content is
//! larger than its room, a drag, two fingers, a wheel and the arrow keys
//! move it. Each sends the command `make` gave with the new value, kept
//! within the scales of `.scale_range(..)` and with no empty space at an
//! edge that the content could cover.
//!
//! What it cannot use goes on to what is around it: the arrows and a swipe
//! while the content fits, and past its edge. So a pager turns its page
//! there (`pager`), and a page scrolls on.
//!
//! The content is moved and sized by the window tree, as `.transform(..)`
//! has it, so what is in it is pressed and read where it shows; this widget
//! only works out the next value. When it moves wrongly, compare what
//! `View` answers with its tests; when it does not move at all, see that
//! `run` keeps the value it is sent.

#[cfg(all(test, feature = "testing"))]
pub(super) mod tests;

use std::any::Any;
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::time::Duration;

use dukui_platform::{Key, Named};

use super::canvas::{DOUBLE_TAP, DOUBLE_TAP_REACH};
use super::look::Shown;
use crate::access::{self, Action, Role};
use crate::command::{Commands, SetsValue, Uses, label_message};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::layout::{Point, Size, Transform, Vector};
use crate::motion::Motion;
use crate::render::Painter;
use crate::standard::Standard;
use crate::style::Outline;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, ScrollDelta, UpdateCx, notch,
    value_command,
};
use crate::window_tree::env::Env;
use crate::{CommandState, CursorShape, Text, format};

/// The scales it goes through where the app does not say.
const RANGE: (f64, f64) = (1.0, 8.0);
/// The scale a double press zooms to where the app does not say.
const DOUBLE_TAP_SCALE: f64 = 2.0;
/// How much larger Zoom In makes it: two of them double it.
const STEP: f64 = std::f64::consts::SQRT_2;
/// How many notches of a wheel double it.
const NOTCHES: f64 = 4.0;
/// How far an arrow key moves it, as a part of the room.
const KEY_MOVE: f64 = 0.15;
/// How far two scales or places may be apart and count as one: less than
/// anyone sees, and more than sums of fractions lose.
const SLACK: f64 = 1e-6;
/// How far from its place a value may have it, in points: more than any
/// picture goes, and little enough for sums with it to be exact.
const FARTHEST: f64 = 1e7;

/// Content to zoom and pan, as [`zoomable`] makes it.
pub struct Zoomable<C> {
    content: Element<C>,
    view: Transform,
    shown: Act,
    send: Rc<dyn Fn(Transform) -> Act>,
    range: (f64, f64),
    double_tap: f64,
    name: Option<Text>,
    /// Where the app's code made it.
    made: MadeAt,
}

/// Shows `content` whole in its room and as `view` moves and sizes it, and
/// lets the person look closer: each change sends the command `make` gives
/// for the new value, which is usually a `view` command.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn zoomable<C, G>(
    content: impl IntoElement<C>,
    view: &Transform,
    make: impl Fn(Transform) -> G,
) -> Zoomable<C>
where
    C: Uses<G>,
    G: Commands + SetsValue<Transform>,
{
    let route = C::route();
    let view = usable(*view);
    let command = value_command(view, make);
    let shown = Act::new(Rc::new(command.clone()), route);
    Zoomable {
        content: content.into_element(),
        view,
        shown,
        send: Rc::new(move |view| Act::new(Rc::new(command.clone().with_value(view)), route)),
        range: RANGE,
        double_tap: DOUBLE_TAP_SCALE,
        name: None,
        made: MadeAt::here(),
    }
}

impl<C> Zoomable<C> {
    /// Zooms from the scale at the start of `range` to the one at its end,
    /// where 1 is the content as it fits, in place of 1 to 8.
    #[must_use]
    pub fn scale_range(mut self, range: RangeInclusive<f64>) -> Zoomable<C> {
        self.range = range.into_inner();
        self
    }

    /// Zooms to `scale` for a double press, in place of 2.
    #[must_use]
    pub fn double_tap_scale(mut self, scale: f64) -> Zoomable<C> {
        self.double_tap = scale;
        self
    }

    /// Reads as `name` to the screen reader, such as "Map of the disk", in
    /// place of its command's label.
    #[must_use]
    pub fn describe(mut self, name: impl Into<Text>) -> Zoomable<C> {
        self.name = Some(name.into());
        self
    }
}

impl<C> IntoElement<C> for Zoomable<C> {
    fn into_element(self) -> Element<C> {
        let (least, most) = self.range;
        assert!(
            least > 0.0 && least <= most && most.is_finite(),
            "a zoomable's scales go from {least} to {most}, which is no range above zero"
        );
        let view = Transform { scale: self.view.scale.clamp(least, most), ..self.view };
        let kind = ZoomableKind {
            view,
            shown: self.shown,
            send: self.send,
            range: self.range,
            double_tap: self.double_tap.clamp(least, most),
            name: self.name,
        };
        // In a node of its own, as the content may have a transform too.
        let content = crate::layout::stack([self.content])
            .transform(view)
            .animate(Motion::Medium)
            .modified(|modifiers| modifiers.leaps = true);
        Element::new(Kind::Widget(Rc::new(kind)), vec![content], false)
            .made(self.made)
            .modified(|modifiers| modifiers.clip = Some(Outline::Rect))
    }
}

#[derive(Clone)]
struct ZoomableKind {
    view: Transform,
    /// The command made for the value that shows: it names the control.
    shown: Act,
    send: Rc<dyn Fn(Transform) -> Act>,
    range: (f64, f64),
    double_tap: f64,
    name: Option<Text>,
}

impl ElementKind for ZoomableKind {
    fn name(&self) -> &'static str {
        "zoomable"
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ZoomableWidget {
            shown: Shown::of(cx.env, &self.shown),
            kind: self.clone(),
            frame: Size::default(),
            content: Size::default(),
            placed: Vector::default(),
            grab: None,
            pressed: None,
        })
    }
}

/// The value that shows with the sizes it is held to: what each way to zoom
/// and to move works out the next value from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    at: Transform,
    /// The room, and the content's size in it at the scale 1.
    frame: Size,
    content: Size,
    range: (f64, f64),
}

impl View {
    /// `at` with its place held to the edges.
    fn held(&self, at: Transform) -> Transform {
        at.clamped_to(self.content, self.frame)
    }

    /// Sized to `scale`, held to the range, with what shows at `point` of
    /// the room staying there.
    fn sized(&self, scale: f64, point: Point) -> Transform {
        let (least, most) = self.range;
        let scale = scale.clamp(least, most);
        let about = self.at.zoomed_about(point, scale / self.at.scale, self.frame);
        // Not the product of the factors, which drifts from the ends.
        self.held(Transform { scale, ..about })
    }

    /// Moved by `by`, as far as the edges let it.
    fn moved(&self, by: Vector) -> Transform {
        self.held(Transform { offset: self.at.offset + by, ..self.at })
    }

    /// Whether there is more of the content than the room shows.
    fn is_larger(&self) -> bool {
        let scale = self.at.scale;
        self.content.width * scale > self.frame.width + SLACK
            || self.content.height * scale > self.frame.height + SLACK
    }

    fn is_closest(&self) -> bool {
        self.at.scale >= self.range.1 - SLACK
    }

    fn is_farthest(&self) -> bool {
        self.at.scale <= self.range.0 + SLACK
    }

    /// The content as it fits, or as near that as the range has it.
    fn fitted(&self) -> Transform {
        let (least, most) = self.range;
        Transform { scale: 1.0_f64.clamp(least, most), ..Transform::default() }
    }

    fn is_fitted(&self) -> bool {
        same(&self.at, &self.fitted())
    }

    /// Zoom In, Zoom Out and Actual Size, each with its reason where it
    /// would change nothing.
    fn offered(&self) -> [(Standard, CommandState); 3] {
        let unless = |ended: bool, reason: &'static str| {
            if ended {
                CommandState::unavailable(Text::message(reason))
            } else {
                CommandState::available()
            }
        };
        [
            (Standard::ZoomIn, unless(self.is_closest(), "dukui-zoom-closest")),
            (Standard::ZoomOut, unless(self.is_farthest(), "dukui-zoom-farthest")),
            (Standard::ZoomReset, unless(self.is_fitted(), "dukui-zoom-fitted")),
        ]
    }

    fn middle(&self) -> Point {
        Point::new(self.frame.width / 2.0, self.frame.height / 2.0)
    }
}

/// `view` in numbers to reckon with: a saved file or a client's command may
/// hold any.
fn usable(view: Transform) -> Transform {
    let or = |number: f64, else_: f64| if number.is_finite() { number } else { else_ };
    let place = |offset: f64| or(offset, 0.0).clamp(-FARTHEST, FARTHEST);
    Transform {
        offset: Vector::new(place(view.offset.x), place(view.offset.y)),
        scale: or(view.scale, 1.0),
        rotation: or(view.rotation, 0.0),
    }
}

/// Whether nobody sees a difference between `one` and `other`.
fn same(one: &Transform, other: &Transform) -> bool {
    let apart = one.offset - other.offset;
    apart.x.abs() < SLACK
        && apart.y.abs() < SLACK
        && (one.scale - other.scale).abs() < SLACK
        && one.rotation == other.rotation
}

/// A drag that moves the content.
#[derive(Clone, Copy)]
struct Grab {
    /// Where the press was.
    from: Point,
    /// Where the content was then.
    offset: Vector,
}

struct ZoomableWidget {
    kind: ZoomableKind,
    shown: Shown,
    frame: Size,
    content: Size,
    /// How far off its place the content was last laid out ([`Self::off`]).
    placed: Vector,
    grab: Option<Grab>,
    /// The last press, when it was in microseconds and where, for a double
    /// press.
    pressed: Option<(u64, Point)>,
}

impl ZoomableWidget {
    fn view(&self) -> View {
        let ZoomableKind { view, range, .. } = self.kind;
        let given = View { at: view, frame: self.frame, content: self.content, range };
        // As the layout holds it.
        View { at: given.held(view), ..given }
    }

    /// How far from the value's place the content is held, so that no empty
    /// space shows at an edge: the room or the content may be another than
    /// when the person moved it.
    fn off(&self) -> Vector {
        self.view().at.offset - self.kind.view.offset
    }

    /// Sends the command for `next` unless it shows already. Returns whether
    /// it did.
    fn go_to(&self, cx: &mut EventCx<'_>, next: Transform) -> bool {
        if !self.shown.available || same(&next, &self.view().at) {
            return false;
        }
        cx.send_edit((self.kind.send)(next));
        true
    }

    /// Zooms by `factor` with what shows at `point` staying there.
    fn zoom(&self, cx: &mut EventCx<'_>, factor: f64, point: Point) -> bool {
        let view = self.view();
        self.go_to(cx, view.sized(view.at.scale * factor, point))
    }

    fn read(&mut self, env: &Env) {
        self.shown = Shown::of(env, &self.kind.shown);
    }

    /// Whether the press at `at`, at `time`, is the second of a double
    /// press.
    fn pressed_twice(&mut self, time: u64, at: Point) -> bool {
        let twice = self.pressed.is_some_and(|(before, place)| {
            Duration::from_micros(time.saturating_sub(before)) <= DOUBLE_TAP
                && (place - at).x.hypot((place - at).y) <= DOUBLE_TAP_REACH
        });
        self.pressed = (!twice).then_some((time, at));
        twice
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let (at, view) = (pointer.position(), self.view());
        match pointer.phase() {
            PointerPhase::Down => {
                if self.pressed_twice(pointer.time(), at) {
                    self.grab = None;
                    let next = if view.is_fitted() {
                        view.sized(self.kind.double_tap, at)
                    } else {
                        view.fitted()
                    };
                    self.go_to(cx, next);
                } else if view.is_larger() {
                    self.grab = Some(Grab { from: at, offset: view.at.offset });
                }
            }
            PointerPhase::Enter | PointerPhase::Move => {
                if let Some(Grab { from, offset }) = self.grab {
                    let moved = Transform { offset: offset + (at - from), ..view.at };
                    self.go_to(cx, view.held(moved));
                }
            }
            PointerPhase::Up | PointerPhase::Leave | PointerPhase::Cancel => self.grab = None,
            PointerPhase::Scroll | PointerPhase::PenGesture => return Handled::No,
        }
        cx.set_cursor(match self.grab {
            Some(_) => CursorShape::Grabbing,
            None if view.is_larger() => CursorShape::Grab,
            None => CursorShape::Default,
        });
        Handled::Yes
    }

    /// Zooms about the pointer with Ctrl held, and else moves the content
    /// the way that the scroll goes most. Where there is no more that way,
    /// the scroll is for what is around it.
    fn scroll(&self, cx: &mut EventCx<'_>, scroll: &ScrollDelta) -> Handled {
        let delta = scroll.delta();
        if scroll.modifiers().control {
            let factor = 2.0_f64.powf(-delta.y / (notch() * NOTCHES));
            self.zoom(cx, factor, scroll.position());
            return Handled::Yes;
        }
        let view = self.view();
        let next = view.moved(-delta);
        let went = next.offset - view.at.offset;
        let along = if delta.x.abs() > delta.y.abs() { went.x } else { went.y };
        if along.abs() < SLACK || !self.go_to(cx, next) {
            return Handled::No;
        }
        Handled::Yes
    }

    /// Moves the content with the arrow keys. At its edge a key pressed anew
    /// is for what is around it, and one still held does nothing there, so
    /// that nobody who holds it to see the edge turns the page.
    fn key(&self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        if !pressed || held.control || held.alt || held.logo || held.shift {
            return Handled::No;
        }
        let view = self.view();
        let Key::Named(named) = key.key() else { return Handled::No };
        let (across, down) = (view.frame.width * KEY_MOVE, view.frame.height * KEY_MOVE);
        // The key says which part of the content to show, so the content
        // goes the other way.
        let by = match named {
            Named::Left => Vector::new(across, 0.0),
            Named::Right => Vector::new(-across, 0.0),
            Named::Up => Vector::new(0.0, down),
            Named::Down => Vector::new(0.0, -down),
            _ => return Handled::No,
        };
        let holds = key.phase() == KeyPhase::Repeat && view.is_larger();
        if self.go_to(cx, view.moved(by)) || holds { Handled::Yes } else { Handled::No }
    }

    /// Zooms in or out by a step about the middle.
    fn step(&self, cx: &mut EventCx<'_>, closer: bool) -> Handled {
        let factor = if closer { STEP } else { 1.0 / STEP };
        self.zoom(cx, factor, self.view().middle());
        Handled::Yes
    }
}

impl AnyWidget for ZoomableWidget {
    fn inspect(&self) -> Vec<(&'static str, String)> {
        let Transform { offset, scale, .. } = self.kind.view;
        vec![("view", format!("{scale:.2} at {:.0}, {:.0}", offset.x, offset.y))]
    }

    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ZoomableKind>() else { return };
        let available = self.shown.available;
        let changed = kind.view != self.kind.view
            || kind.range != self.kind.range
            || kind.name != self.kind.name;
        self.kind = kind.clone();
        if self.off() != self.placed {
            cx.relayout();
        }
        self.read(cx.env);
        if changed || available != self.shown.available {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.content = cx.measure(0, room.loosen());
        // All of its room, so that what is zoomed has it to show in.
        let side = |most: f64, own: f64| if most.is_finite() { most } else { own };
        self.frame = room.fit(Size::new(
            side(room.max.width, self.content.width),
            side(room.max.height, self.content.height),
        ));
        let middle = |room: f64, own: f64| (room - own) / 2.0;
        let corner = Point::new(
            middle(self.frame.width, self.content.width),
            middle(self.frame.height, self.content.height),
        );
        self.placed = self.off();
        cx.place(0, corner + self.placed, self.content);
        self.frame
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        cx.paint_children(painter);
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        if !self.shown.available {
            return Handled::No;
        }
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Scroll(scroll) => self.scroll(cx, scroll),
            Event::Key(key) => self.key(cx, key),
            Event::Standard(Standard::ZoomIn) | Event::Action(Action::Increment) => {
                self.step(cx, true)
            }
            Event::Standard(Standard::ZoomOut) | Event::Action(Action::Decrement) => {
                self.step(cx, false)
            }
            Event::Standard(Standard::ZoomReset) => {
                self.go_to(cx, self.view().fitted());
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn standards(&self) -> Vec<(Standard, CommandState)> {
        let mut offered = self.view().offered().to_vec();
        if !self.shown.available
            && let Some(reason) = &self.shown.reason
        {
            offered.iter_mut().for_each(|(_, state)| {
                *state = CommandState::unavailable(reason.clone());
            });
        }
        offered
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        let name = self.kind.name.clone();
        node.set_name(name.unwrap_or_else(|| label_message(&*self.kind.shown.command)));
        node.set_value_text(format::percent(self.kind.view.scale));
        if !self.shown.available {
            return;
        }
        let view = self.view();
        if !view.is_closest() {
            node.add_action(Action::Increment);
            node.add_command(access::CLOSER_ID, label_message(&Standard::ZoomIn));
        }
        if !view.is_farthest() {
            node.add_action(Action::Decrement);
            node.add_command(access::FARTHER_ID, label_message(&Standard::ZoomOut));
        }
    }
}
