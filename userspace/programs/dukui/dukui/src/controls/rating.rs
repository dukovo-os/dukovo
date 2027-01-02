// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `rating(value, make)`: a number of stars out of five that the person
//! sets, and `rating_shown(value)`, which only shows one (section 12).
//!
//! The stars are filled from the start edge, to whole stars or, for a value
//! between two, a half. The pointer previews what a press would set, and
//! `.halves()` lets the person choose halves; a press on the value that
//! shows takes it to none only with `.clearable()`. The screen reader reads
//! a slider with the value in words, or, for one that only shows, a meter.
//! Filled and empty stars differ by their fill, so high contrast keeps them
//! apart without color.
//!
//! When a star is filled wrongly, compare `filled` with the value the view
//! gave, which is held to the nearest half.

use std::any::Any;
use std::marker::PhantomData;
use std::rc::Rc;

use dukui_platform::{Key, Named};
use dukui_render::geometry::{Path, Point, Rect, Size};
use dukui_render::stroke::{Join, StrokeStyle};
use dukui_tokens::Token;

use super::look::{Shown, control_height, from_start};
use crate::Text;
use crate::access::{self, Action, Role};
use crate::command::{Commands, SetsValue, Uses, label_message};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, UpdateCx, value_command,
};
use crate::window_tree::env::{Direction, Env};

/// How many stars a rating has.
const STARS: f32 = 5.0;

/// A rating the person sets, as `rating(value, make)` makes it.
pub struct Rating<C, G> {
    value: f32,
    command: G,
    halves: bool,
    clearable: bool,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// Five stars showing `value`, whose change sends the command `make` gives
/// for the new number of stars.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command.
#[track_caller]
pub fn rating<C, G>(value: f32, make: impl Fn(f32) -> G) -> Rating<C, G>
where
    G: Commands + SetsValue<f32>,
{
    let value = held(value);
    Rating {
        value,
        command: value_command(value, make),
        halves: false,
        clearable: false,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G> Rating<C, G> {
    /// Lets the person choose half stars.
    #[must_use]
    pub fn halves(mut self) -> Rating<C, G> {
        self.halves = true;
        self
    }

    /// Lets the person take the rating back: a press on the value that shows,
    /// Home or 0 sets no stars.
    #[must_use]
    pub fn clearable(mut self) -> Rating<C, G> {
        self.clearable = true;
        self
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<f32>> IntoElement<C> for Rating<C, G> {
    fn into_element(self) -> Element<C> {
        let route = C::route();
        let command = self.command;
        let shown = Act::new(Rc::new(command.clone()), route);
        let send = move |value: f32| Act::new(Rc::new(command.clone().with_value(value)), route);
        let choose = Choose {
            shown,
            send: Rc::new(send),
            step: if self.halves { 0.5 } else { 1.0 },
            clearable: self.clearable,
        };
        let kind = RatingKind { value: self.value, choose: Some(choose) };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made)
    }
}

/// A rating that only shows, as `rating_shown(value)` makes it.
pub struct RatingShown {
    value: f32,
    made: MadeAt,
}

/// Five stars showing `value`, to the nearest half, which the person cannot
/// change: what others gave. A screen reader reads it by the name that
/// `.accessible_name` gives it.
#[must_use]
#[track_caller]
pub fn rating_shown(value: f32) -> RatingShown {
    RatingShown { value: held(value), made: MadeAt::here() }
}

impl<C> IntoElement<C> for RatingShown {
    fn into_element(self) -> Element<C> {
        let kind = RatingKind { value: self.value, choose: None };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(self.made)
    }
}

/// `value` as a rating holds it: the nearest half from 0 to 5, with 0 for
/// what is no number.
fn held(value: f32) -> f32 {
    if value.is_nan() { 0.0 } else { (value.clamp(0.0, STARS) * 2.0).round() / 2.0 }
}

/// `value` in words: "4 and a half stars of 5".
fn in_words(value: f32) -> Text {
    let half = if value.fract() > 0.0 { "yes" } else { "no" };
    // Within 0 and STARS, so the cast keeps the whole stars.
    Text::message("dukui-rating-value").arg("half", half).arg("whole", value.floor() as u32)
}

/// What the person may do with a rating.
#[derive(Clone)]
struct Choose {
    /// The command made for the value that shows: it names the control.
    shown: Act,
    send: Rc<dyn Fn(f32) -> Act>,
    step: f32,
    clearable: bool,
}

impl Choose {
    /// The least the person may set.
    fn least(&self) -> f32 {
        if self.clearable { 0.0 } else { self.step }
    }

    /// The value a step above `value`, or below it. One between two steps
    /// goes to the next of them, and one below the least goes no lower and no
    /// higher.
    fn stepped(&self, value: f32, up: bool) -> f32 {
        let steps = value / self.step;
        if up {
            (steps.floor() + 1.0) * self.step
        } else {
            ((steps.ceil() - 1.0) * self.step).max(self.least()).min(value)
        }
    }

    /// `value` as near as the person may set it.
    fn settle(&self, value: f32) -> f32 {
        ((value / self.step).round() * self.step).clamp(self.least(), STARS)
    }
}

#[derive(Clone)]
pub(crate) struct RatingKind {
    value: f32,
    choose: Option<Choose>,
}

impl ElementKind for RatingKind {
    fn name(&self) -> &'static str {
        "rating"
    }

    fn form_label(&self) -> Option<Text> {
        self.choose.as_ref().map(|choose| label_message(&*choose.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        self.choose.as_ref().map(|choose| &choose.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        let mut widget = RatingWidget {
            kind: self.clone(),
            shown: Shown { available: true, reason: None },
            preview: None,
            star: 0.0,
        };
        widget.read(cx.env);
        Box::new(widget)
    }
}

struct RatingWidget {
    kind: RatingKind,
    shown: Shown,
    /// What a press where the pointer is would set.
    preview: Option<f32>,
    /// A star's side.
    star: f64,
}

impl RatingWidget {
    fn read(&mut self, env: &Env) {
        if let Some(choose) = &self.kind.choose {
            self.shown = Shown::of(env, &choose.shown);
        }
    }

    /// The value a press `x` from the left edge sets, in a widget `width`
    /// wide that reads in `direction`.
    fn value_at(&self, choose: &Choose, x: f64, width: f64, direction: Direction) -> f32 {
        let along = match direction {
            Direction::LeftToRight => x,
            Direction::RightToLeft => width - x,
        };
        // Bounded to the stars by `settle`, so the cast keeps the value.
        let stars = (along / self.star / f64::from(choose.step)).ceil() as f32 * choose.step;
        stars.clamp(choose.step, STARS)
    }

    /// Sends `wanted`, unless the rating holds it already.
    fn set(&self, cx: &mut EventCx<'_>, wanted: f32) {
        let Some(choose) = &self.kind.choose else { return };
        let value = choose.settle(wanted);
        if self.shown.available && wanted != self.kind.value && value != self.kind.value {
            cx.send_edit((choose.send)(value));
        }
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        let Some(choose) = self.kind.choose.clone() else { return Handled::No };
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let size = cx.size();
        let x = pointer.position().x;
        let value = self.value_at(&choose, x, size.width, cx.direction());
        let before = self.preview;
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => {
                let over = (0.0..self.star * f64::from(STARS)).contains(&match cx.direction() {
                    Direction::LeftToRight => x,
                    Direction::RightToLeft => size.width - x,
                });
                self.preview = (over && self.shown.available).then_some(value);
            }
            PointerPhase::Down => {
                let cleared = choose.clearable && value == self.kind.value;
                self.set(cx, if cleared { 0.0 } else { value });
                self.preview = None;
            }
            PointerPhase::Leave | PointerPhase::Cancel => self.preview = None,
            PointerPhase::Up | PointerPhase::Scroll | PointerPhase::PenGesture => {}
        }
        if before != self.preview {
            cx.repaint();
        }
        Handled::Yes
    }

    fn key(&self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let Some(choose) = &self.kind.choose else { return Handled::No };
        let held = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        if !pressed || held.control || held.alt || held.logo {
            return Handled::No;
        }
        let value = self.kind.value;
        let forward = match cx.direction() {
            Direction::LeftToRight => Named::Right,
            Direction::RightToLeft => Named::Left,
        };
        let wanted = match key.key() {
            Key::Named(Named::Up) => choose.stepped(value, true),
            Key::Named(Named::Down) => choose.stepped(value, false),
            Key::Named(named @ (Named::Left | Named::Right)) => {
                choose.stepped(value, *named == forward)
            }
            Key::Named(Named::Home) => choose.least(),
            Key::Named(Named::End) => STARS,
            Key::Character(typed) => match typed.parse::<u8>() {
                Ok(0) if !choose.clearable => return Handled::Yes,
                Ok(digit @ 0..=5) => f32::from(digit),
                _ => return Handled::No,
            },
            _ => return Handled::No,
        };
        self.set(cx, wanted);
        Handled::Yes
    }
}

impl AnyWidget for RatingWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<RatingKind>() else { return };
        let (value, available) = (self.kind.value, self.shown.available);
        let reason = self.shown.reason.clone();
        self.kind = kind.clone();
        self.read(cx.env);
        if value != self.kind.value || available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        } else if reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        self.star = cx.icon_size();
        let height = control_height(cx.inherited.tokens, cx.control_size()).max(self.star);
        room.fit(Size::new(self.star * f64::from(STARS), height))
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let value = self.preview.unwrap_or(self.kind.value);
        let dim = if self.shown.available { 1.0 } else { 0.55 };
        let line = 1.0 + f64::from(cx.high_contrast()) * 0.5;
        painter.opacity(dim, |painter| {
            let top = bounds.top() + ((bounds.height() - self.star) / 2.0).round();
            for index in 0..5_u8 {
                let start = f64::from(index) * self.star;
                let left = from_start(bounds, cx.direction(), start, self.star);
                let cell = Rect::new(Point::new(left, top), Size::new(self.star, self.star));
                let shape = star(cell);
                let filled = f64::from((value - f32::from(index)).clamp(0.0, 1.0));
                if filled > 0.0 {
                    // The half that is filled is the one the reading starts at.
                    let width = self.star * filled;
                    let from = from_start(cell, cx.direction(), 0.0, width);
                    let part = Rect::new(Point::new(from, top), Size::new(width, self.star));
                    painter.clip(&part, |painter| painter.fill(&shape, cx.color(Token::Warn)));
                }
                let ink = if filled >= 1.0 { Token::Warn } else { Token::Muted };
                let stroke = StrokeStyle::new(line).join(Join::Round);
                painter.stroke(&shape, cx.color(ink), &stroke);
            }
        });
    }

    fn focus(&self) -> Focus {
        if self.kind.choose.is_some() && self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) => self.key(cx, key),
            Event::Action(action) => {
                let Some(choose) = &self.kind.choose else { return Handled::No };
                let wanted = match action {
                    Action::Increment => choose.stepped(self.kind.value, true),
                    Action::Decrement => choose.stepped(self.kind.value, false),
                    // A value of the reader's is held as any other is.
                    Action::SetValue(wanted) => *wanted as f32,
                    _ => return Handled::No,
                };
                self.set(cx, wanted);
                Handled::Yes
            }
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let value = f64::from(self.kind.value);
        node.set_value(value, 0.0..=f64::from(STARS));
        node.set_value_text(in_words(self.kind.value));
        let Some(choose) = &self.kind.choose else {
            node.set_role(Role::Meter);
            return;
        };
        node.set_role(Role::Slider);
        node.name_by_command(&*choose.shown.command);
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => {
                node.add_action(Action::Increment);
                node.add_action(Action::Decrement);
                node.add_action(Action::SetValue(value));
            }
        }
    }
}

/// A five-pointed star in the middle of `cell`.
fn star(cell: Rect) -> Path {
    let center = cell.center();
    let (outer, inner) = (cell.width() / 2.0 - 1.0, cell.width() / 4.2);
    let mut path = Path::new();
    for point in 0..10_u8 {
        let radius = if point % 2 == 0 { outer } else { inner };
        let angle = std::f64::consts::PI * (f64::from(point) / 5.0) - std::f64::consts::FRAC_PI_2;
        let at = Point::new(center.x + radius * angle.cos(), center.y + radius * angle.sin());
        if point == 0 {
            path.move_to(at);
        } else {
            path.line_to(at);
        }
    }
    path.close();
    path
}

#[cfg(test)]
mod tests;
