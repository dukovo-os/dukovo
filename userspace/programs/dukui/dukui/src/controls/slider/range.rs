// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `range_slider(range, make)`: the two ends of a range, each set by a thumb
//! on one track (sections 10.1 and 12).
//!
//! The widget draws the track, the band between the thumbs and both thumbs,
//! and takes the pointer: a thumb is dragged alone, the band between them
//! moves both, and a click outside takes the nearer thumb there. Each thumb
//! is also a child widget of its own, which paints nothing and stands where
//! the thumb is, so the keyboard has two stops and the screen reader two
//! sliders, each with the range the other leaves it, as the pattern of a
//! slider with two thumbs has them.
//!
//! The thumbs never pass each other, and `.gap(v)` keeps them at least `v`
//! apart. The scale, the keys and the drawing are `slider`'s. When a thumb
//! stops short of where it should go, compare the gap and the step the view
//! gave; `range/tests.rs` holds each rule.

use std::any::Any;
use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::Key;
use dukui_render::geometry::{Point, Size};
use dukui_text::{Laid, TextStyle};

use super::{
    Scale, SliderValue, Spoken, THUMB, TIP_STAYS, Tip, Way, from_left, key_move, names_the_same,
    paint_ends, paint_thumb, paint_track, room_beside, scale_of, sealed, tip_surface,
};
use crate::Text;
use crate::access::{self, Action, Role};
use crate::command::{Commands, SetsValue, Uses, label_message};
use crate::controls::look::{Shown, control_height};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::render::Painter;
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Event, EventCx, Focus, Handled, KeyEvent, KeyPhase,
    LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, Surface, UpdateCx,
};
use crate::window_tree::env::{Direction, Env};

/// How wide a range slider is when its parent gives it room to choose.
const NATURAL_WIDTH: f64 = 182.0;

/// A range slider, as `range_slider(range, make)` makes it.
pub struct RangeSlider<C, G, V> {
    value: RangeInclusive<V>,
    command: G,
    range: Option<(V, V)>,
    step: Option<V>,
    page: Option<V>,
    gap: Option<V>,
    ends: Option<(Text, Text)>,
    said: Option<Spoken>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// A slider with two thumbs showing `range`, whose change sends the command
/// `make` gives for the new range.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command; and, once it becomes an
/// element, as [`slider`](super::slider) does.
#[track_caller]
pub fn range_slider<C, G, V>(
    range: RangeInclusive<V>,
    make: impl Fn(RangeInclusive<V>) -> G,
) -> RangeSlider<C, G, V>
where
    G: Commands + SetsValue<RangeInclusive<V>>,
    V: SliderValue + Copy,
{
    let (low, high) = (*range.start(), *range.end());
    let command = make(low..=high);
    if let Some(other) = super::different(low) {
        debug_assert!(
            command.clone().with_value(other..=high) == make(other..=high),
            "the `make` of the range slider for {command:?} does more than place its argument \
             in the command's value field: it must make the same command for either value"
        );
    }
    RangeSlider {
        value: range,
        command,
        range: None,
        step: None,
        page: None,
        gap: None,
        ends: None,
        said: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

impl<C, G, V: SliderValue + Copy> RangeSlider<C, G, V> {
    /// Spans `range` in place of the command's own.
    #[must_use]
    pub fn range(mut self, range: RangeInclusive<V>) -> RangeSlider<C, G, V> {
        self.range = Some(range.into_inner());
        self
    }

    /// Moves a thumb by `step` for each press of an arrow key, and keeps
    /// both on the multiples of `step` from the start of the range.
    #[must_use]
    pub fn step(mut self, step: V) -> RangeSlider<C, G, V> {
        self.step = Some(step);
        self
    }

    /// Moves a thumb by `page` for Page Up and Page Down, in place of a
    /// tenth of the range.
    #[must_use]
    pub fn page(mut self, page: V) -> RangeSlider<C, G, V> {
        self.page = Some(page);
        self
    }

    /// Keeps the thumbs at least `gap` apart; without it they may meet.
    #[must_use]
    pub fn gap(mut self, gap: V) -> RangeSlider<C, G, V> {
        self.gap = Some(gap);
        self
    }

    /// Shows a word at each end of the track: `low` at its start and `high`
    /// at its end.
    #[must_use]
    pub fn ends(mut self, low: impl Into<Text>, high: impl Into<Text>) -> RangeSlider<C, G, V> {
        self.ends = Some((low.into(), high.into()));
        self
    }

    /// Reads a thumb's value as `said` gives it, in the tip over the thumb
    /// and to the screen reader, in place of the number in the person's
    /// formats.
    #[must_use]
    pub fn said(mut self, said: impl Fn(V) -> Text + 'static) -> RangeSlider<C, G, V> {
        self.said = Some(Rc::new(move |position| said(V::at_position(position))));
        self
    }
}

impl<C, G, V> IntoElement<C> for RangeSlider<C, G, V>
where
    C: Uses<G>,
    G: Commands + SetsValue<RangeInclusive<V>>,
    V: SliderValue + Copy,
{
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let route = C::route();
        let position = sealed::Position::position;
        let (low, high) = (self.value.start().position(), self.value.end().position());
        let scale = scale_of(
            &self.command,
            low,
            self.range.map(|(low, high)| (position(low), position(high))),
            self.step.map(position),
            self.page.map(position),
            V::LEAST_STEP,
        );
        // A NaN is the end of the range it stands for, and an end below the
        // start is the start.
        let low = if low.is_nan() { scale.low } else { low };
        let high = if high.is_nan() { scale.high } else { high.max(low) };
        let command = self.command;
        let shown = Act::new(
            Rc::new(command.clone().with_value(V::at_position(low)..=V::at_position(high))),
            route,
        );
        let send = move |low: f64, high: f64| {
            let range = V::at_position(low)..=V::at_position(high);
            Act::new(Rc::new(command.clone().with_value(range)), route)
        };
        // A gap wider than the range leaves the thumbs at its two ends, and
        // one that is no number is none.
        let gap = self.gap.map_or(0.0, position).max(0.0).min(scale.high - scale.low);
        let kind = Rc::new(RangeKind {
            low,
            high,
            gap,
            scale,
            shown,
            send: Rc::new(send),
            normalize: |position| V::at_position(position).position(),
            ends: self.ends,
            spoken: self.said.unwrap_or_else(|| Rc::new(V::spoken)),
        });
        let thumbs = [End::Low, End::High].map(|end| {
            let thumb = ThumbKind { range: Rc::clone(&kind), end };
            Element::new(Kind::Widget(Rc::new(thumb)), Vec::new(), false)
        });
        Element::new(Kind::Widget(kind), thumbs.into(), false).made(made)
    }
}

/// Which of the two thumbs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Low,
    High,
}

impl End {
    /// The child of the range slider that the thumb is.
    fn child(self) -> usize {
        match self {
            End::Low => 0,
            End::High => 1,
        }
    }
}

#[derive(Clone)]
pub(crate) struct RangeKind {
    low: f64,
    high: f64,
    /// The least distance between the thumbs.
    gap: f64,
    scale: Scale,
    /// The command made for the range that shows: it names the control.
    shown: Act,
    /// The command with the range between two places of the track.
    send: Rc<dyn Fn(f64, f64) -> Act>,
    /// A place as the value type holds it.
    normalize: fn(f64) -> f64,
    ends: Option<(Text, Text)>,
    spoken: Spoken,
}

impl RangeKind {
    fn value(&self, end: End) -> f64 {
        match end {
            End::Low => self.low,
            End::High => self.high,
        }
    }

    /// The places the thumb `end` may go to: the track's, as far as the
    /// other thumb and the gap leave it, on the step's grid.
    fn bounds(&self, end: End) -> (f64, f64) {
        let scale = &self.scale;
        match end {
            End::Low => (scale.low, scale.on_grid(self.high - self.gap, false).max(scale.low)),
            End::High => (scale.on_grid(self.low + self.gap, true).min(scale.high), scale.high),
        }
    }

    /// Sends the range with the thumb `end` as near `wanted` as it may go,
    /// unless it is there already. Returns the place it went to.
    fn move_end(&self, cx: &mut EventCx<'_>, end: End, wanted: f64) -> Option<f64> {
        let (least, most) = self.bounds(end);
        let place = (self.normalize)(self.scale.settle(wanted).max(least).min(most));
        let now = self.value(end);
        // Thumbs that the app has closer than the gap: one that is moved
        // toward the other stays rather than jump away from it.
        if place == now || (wanted != now && (place > now) != (wanted > now)) {
            return None;
        }
        match end {
            End::Low => cx.send_edit((self.send)(place, self.high)),
            End::High => cx.send_edit((self.send)(self.low, place)),
        }
        Some(place)
    }

    /// Sends both thumbs moved by `by` from `low` and `high`, their places
    /// as far apart as they were and both on the track. Returns where the low
    /// one went.
    fn move_both(&self, cx: &mut EventCx<'_>, low: f64, high: f64, by: f64) -> Option<f64> {
        let width = high - low;
        let most = (self.scale.high - width).max(self.scale.low);
        let moved = (self.normalize)(self.scale.settle(low + by).max(self.scale.low).min(most));
        if moved == self.low {
            return None;
        }
        let other = (self.normalize)((moved + width).min(self.scale.high));
        cx.send_edit((self.send)(moved, other));
        Some(moved)
    }
}

impl ElementKind for RangeKind {
    fn name(&self) -> &'static str {
        "range slider"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(RangeWidget::new(self.clone(), cx.env))
    }
}

/// What the pointer drags.
#[derive(Clone, Copy, Debug)]
enum Grab {
    /// One thumb, held this far from its middle.
    Thumb(End, f64),
    /// Both, by the band between them: where the press was, and the range
    /// it was on.
    Band { from: f64, low: f64, high: f64 },
    /// Two thumbs at one place, pressed there: the way the pointer goes
    /// first says which of them it drags.
    Either(f64),
}

struct RangeWidget {
    kind: RangeKind,
    shown: Shown,
    /// The thumb the pointer is over.
    hot: Option<End>,
    grab: Option<Grab>,
    /// The thumb the value's tip is over, while it shows.
    tip: Option<(End, Tip)>,
    tip_version: u64,
    size: Size,
    direction: Direction,
    ends: Option<(Arc<Laid>, Arc<Laid>)>,
}

impl RangeWidget {
    fn new(kind: RangeKind, env: &Env) -> RangeWidget {
        let shown = Shown::of(env, &kind.shown);
        RangeWidget {
            kind,
            shown,
            hot: None,
            grab: None,
            tip: None,
            tip_version: 0,
            size: Size::default(),
            direction: Direction::LeftToRight,
            ends: None,
        }
    }

    /// Where the track runs in a widget `width` wide.
    fn way(&self, width: f64) -> Way {
        let beside = room_beside(self.ends.as_ref());
        Way::new(width, beside, beside)
    }

    fn along(&self, value: f64, width: f64) -> f64 {
        self.way(width).along(&self.kind.scale, value)
    }

    /// The thumb whose middle `along` from the start edge is on: the nearer
    /// one of two.
    fn thumb_at(&self, along: f64, width: f64) -> Option<End> {
        let [low, high] =
            [self.kind.low, self.kind.high].map(|value| (along - self.along(value, width)).abs());
        let end = if low <= high { End::Low } else { End::High };
        (low.min(high) <= THUMB / 2.0).then_some(end)
    }

    /// Shows the value's tip over the thumb `end`, which went to `value`.
    fn told(&mut self, cx: &mut EventCx<'_>, end: End, value: f64) {
        let stays = crate::system::accessibility().timeout(TIP_STAYS);
        self.tip = Some((end, Tip { value, until: cx.now().saturating_add(stays) }));
        self.tip_version += 1;
        cx.repaint();
    }

    fn drag_end(&mut self, cx: &mut EventCx<'_>, end: End, along: f64) {
        let width = cx.size().width;
        let wanted = self.way(width).place(&self.kind.scale, along);
        if let Some(value) = self.kind.move_end(cx, end, wanted) {
            self.told(cx, end, value);
        }
    }

    fn drag(&mut self, cx: &mut EventCx<'_>, grab: Grab, along: f64) {
        match grab {
            Grab::Thumb(end, off) => self.drag_end(cx, end, along - off),
            Grab::Either(from) if (along - from).abs() >= 1.0 => {
                let end = if along > from { End::High } else { End::Low };
                self.grab = Some(Grab::Thumb(end, 0.0));
                cx.focus_child(end.child());
                self.drag_end(cx, end, along);
            }
            Grab::Either(_) => {}
            Grab::Band { from, low, high } => {
                let width = cx.size().width;
                let travel = width - 2.0 * room_beside(self.ends.as_ref()) - THUMB;
                if travel <= 0.0 {
                    return;
                }
                let span = self.kind.scale.high - self.kind.scale.low;
                let by = (along - from) / travel * span;
                if let Some(value) = self.kind.move_both(cx, low, high, by) {
                    self.told(cx, End::Low, value);
                }
            }
        }
    }

    fn press(&mut self, cx: &mut EventCx<'_>, along: f64) {
        let width = cx.size().width;
        let (low, high) = (self.along(self.kind.low, width), self.along(self.kind.high, width));
        match self.thumb_at(along, width) {
            Some(_) if (high - low).abs() < 1.0 => self.grab = Some(Grab::Either(along)),
            Some(end) => {
                self.grab = Some(Grab::Thumb(end, along - self.along(self.kind.value(end), width)));
                cx.focus_child(end.child());
            }
            None if along > low && along < high => {
                let (low, high) = (self.kind.low, self.kind.high);
                self.grab = Some(Grab::Band { from: along, low, high });
            }
            None => {
                let end = if along < low { End::Low } else { End::High };
                self.grab = Some(Grab::Thumb(end, 0.0));
                cx.focus_child(end.child());
                self.drag_end(cx, end, along);
            }
        }
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let width = cx.size().width;
        let along = from_left(pointer.position().x, width, cx.direction());
        let (hot, held) = (self.hot, self.grab.is_some());
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => match self.grab {
                // A drag may outlast the command's being able to run.
                Some(grab) if self.shown.available => self.drag(cx, grab, along),
                Some(_) => {}
                None => self.hot = self.thumb_at(along, width),
            },
            PointerPhase::Down if self.shown.available => self.press(cx, along),
            PointerPhase::Up => {
                self.grab = None;
                self.hot = self.thumb_at(along, width);
            }
            PointerPhase::Leave | PointerPhase::Cancel => {
                self.hot = None;
                self.grab = None;
            }
            PointerPhase::Down | PointerPhase::Scroll | PointerPhase::PenGesture => {}
        }
        if (hot, held) != (self.hot, self.grab.is_some()) {
            cx.repaint();
        }
        Handled::Yes
    }
}

impl AnyWidget for RangeWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<RangeKind>() else { return };
        let (available, reason) = (self.shown.available, self.shown.reason.clone());
        // The thumbs are children, so a value that moves them lays out.
        let moved = (kind.low, kind.high) != (self.kind.low, self.kind.high)
            || kind.scale != self.kind.scale
            || kind.ends != self.kind.ends;
        let renamed = !names_the_same(&kind.shown, &self.kind.shown);
        self.kind = kind.clone();
        self.shown = Shown::of(cx.env, &self.kind.shown);
        if moved {
            cx.relayout();
        }
        if available != self.shown.available {
            cx.repaint();
        }
        if renamed || available != self.shown.available || reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size());
        let small = TextStyle::caption();
        self.ends = self.kind.ends.as_ref().map(|(low, high)| {
            let (low, high) = (cx.env().text(low), cx.env().text(high));
            (cx.line(&low, &small, None), cx.line(&high, &small, None))
        });
        let beside = room_beside(self.ends.as_ref());
        let size = room.fit(Size::new(NATURAL_WIDTH + 2.0 * beside, height));
        self.size = size;
        self.direction = cx.inherited.direction;
        let thumb = Size::new(THUMB, size.height);
        for end in [End::Low, End::High] {
            // A child's place is from the start edge, which a right-to-left
            // region has at the right.
            let start = self.along(self.kind.value(end), size.width) - THUMB / 2.0;
            cx.measure(end.child(), Constraints::tight(thumb));
            cx.place(end.child(), Point::new(start, 0.0), thumb);
        }
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = if self.shown.available { 1.0 } else { 0.55 };
        painter.opacity(dim, |painter| {
            let way = self.way(bounds.width());
            paint_ends(self.ends.as_ref(), way, cx, painter, bounds);
            let [low, high] =
                [self.kind.low, self.kind.high].map(|value| self.along(value, bounds.width()));
            let track = way.area(bounds, cx.direction());
            paint_track(cx, painter, track, low - way.before, high - low);
            for (end, along) in [(End::Low, low), (End::High, high)] {
                let held = match self.grab {
                    Some(Grab::Thumb(held, _)) => held == end,
                    Some(Grab::Band { .. }) => true,
                    Some(Grab::Either(_)) | None => false,
                };
                let hot = self.shown.available && self.hot == Some(end);
                paint_thumb(cx, painter, bounds, along, held, hot);
            }
        });
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let (_, tip) = self.tip.as_ref()?;
        let along = self.along(tip.value, self.size.width);
        let middle = from_left(along, self.size.width, self.direction);
        let words = (self.kind.spoken)(tip.value);
        Some(tip_surface(words, self.tip_version, middle, self.size.height))
    }

    fn due(&self) -> Option<Duration> {
        self.tip.as_ref().map(|(_, tip)| tip.until)
    }

    fn tick(&mut self, now: Duration) -> bool {
        if self.tip.as_ref().is_some_and(|(_, tip)| tip.until <= now) {
            self.tip = None;
            self.tip_version += 1;
            return true;
        }
        false
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        node.set_role(Role::Group);
        node.name_by_command(&*self.kind.shown.command);
        match &self.shown.reason {
            Some(reason) if !self.shown.available => node.set_disabled(reason.clone()),
            _ => {}
        }
    }
}

/// A thumb of a range slider, as the keyboard and the screen reader have it.
/// The range slider draws it and takes the pointer on it.
#[derive(Clone)]
struct ThumbKind {
    range: Rc<RangeKind>,
    end: End,
}

impl ElementKind for ThumbKind {
    fn name(&self) -> &'static str {
        "range slider thumb"
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(ThumbWidget {
            shown: Shown::of(cx.env, &self.range.shown),
            kind: self.clone(),
            tip: None,
            tip_version: 0,
            height: 0.0,
        })
    }
}

struct ThumbWidget {
    kind: ThumbKind,
    shown: Shown,
    /// The value's tip, after a key moved the thumb.
    tip: Option<Tip>,
    tip_version: u64,
    height: f64,
}

impl ThumbWidget {
    fn key(&mut self, cx: &mut EventCx<'_>, key: &KeyEvent) -> Handled {
        let held = key.modifiers();
        let pressed = matches!(key.phase(), KeyPhase::Down | KeyPhase::Repeat);
        if !pressed || held.control || held.alt || held.logo {
            return Handled::No;
        }
        let Key::Named(named) = key.key() else { return Handled::No };
        let (range, end) = (&self.kind.range, self.kind.end);
        let Some(wanted) = key_move(&range.scale, range.value(end), *named, cx.direction()) else {
            return Handled::No;
        };
        if self.shown.available
            && let Some(value) = range.move_end(cx, end, wanted)
        {
            let stays = crate::system::accessibility().timeout(TIP_STAYS);
            self.tip = Some(Tip { value, until: cx.now().saturating_add(stays) });
            self.tip_version += 1;
            cx.repaint();
        }
        Handled::Yes
    }

    fn act(&self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        let (range, end) = (&self.kind.range, self.kind.end);
        let value = range.value(end);
        let wanted = match action {
            Action::Increment => range.scale.moved(value, 1.0, false),
            Action::Decrement => range.scale.moved(value, -1.0, false),
            Action::SetValue(wanted) => *wanted,
            _ => return Handled::No,
        };
        if self.shown.available {
            range.move_end(cx, end, wanted);
        }
        Handled::Yes
    }
}

impl AnyWidget for ThumbWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<ThumbKind>() else { return };
        let changed = (kind.range.low, kind.range.high, kind.range.gap)
            != (self.kind.range.low, self.kind.range.high, self.kind.range.gap)
            || kind.range.scale != self.kind.range.scale;
        let (available, reason) = (self.shown.available, self.shown.reason.clone());
        self.kind = kind.clone();
        self.shown = Shown::of(cx.env, &self.kind.range.shown);
        if changed || available != self.shown.available || reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, _cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let size = room.fit(Size::new(THUMB, room.max.height));
        self.height = size.height;
        size
    }

    fn paint(&self, _cx: &mut PaintCx<'_>, _painter: &mut Painter<'_>) {}

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let tip = self.tip.as_ref()?;
        let words = (self.kind.range.spoken)(tip.value);
        Some(tip_surface(words, self.tip_version, THUMB / 2.0, self.height))
    }

    fn due(&self) -> Option<Duration> {
        self.tip.as_ref().map(|tip| tip.until)
    }

    fn tick(&mut self, now: Duration) -> bool {
        if self.tip.as_ref().is_some_and(|tip| tip.until <= now) {
            self.tip = None;
            self.tip_version += 1;
            return true;
        }
        false
    }

    fn event(&mut self, cx: &mut EventCx<'_>, event: &Event) -> Handled {
        match event {
            Event::Key(key) => self.key(cx, key),
            Event::Action(action) => self.act(cx, action),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let (range, end) = (&self.kind.range, self.kind.end);
        let name = match end {
            End::Low => "dukui-range-low",
            End::High => "dukui-range-high",
        };
        let value = range.value(end);
        let (least, most) = range.bounds(end);
        node.set_role(Role::Slider);
        node.set_name(Text::message(name).arg("name", label_message(&*range.shown.command)));
        node.set_value(value, least..=most);
        node.set_value_text((range.spoken)(value));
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

#[cfg(test)]
mod tests;
