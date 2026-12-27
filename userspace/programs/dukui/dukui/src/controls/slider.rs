// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `slider(value, make)`: a number within a range, or a `Duration`, set by
//! dragging a thumb along a track (sections 10.1 and 12).
//!
//! The control shows the value it is given and keeps none of its own: each
//! step of the thumb sends the command `make` gave for the value that
//! shows, with the new value in its value field, as an edit, so the undo
//! steps of one drag merge into one. The track spans the range the view
//! gives with `.range(..)`, or else the command's `#[command(range = ..)]`.
//! The keys move one hundredth of the range, or `.step(..)` when the view
//! gives one, Page Up and Page Down a tenth, and Home and End to the ends.
//! A click on the track puts the thumb there and the person may go on
//! dragging. `.page(..)` says how far Page Up and Page Down go instead.
//!
//! `.mark(..)` draws a small line under the track at a value worth finding
//! again, such as the one the system is built with, and a thumb that is
//! dragged near it catches on it. `.ends(..)` has a word at each end of the
//! track, `.said(..)` says what a value reads as, in the tip and to the
//! screen reader, and `.value_shown()` has that after the track as well.
//! `.track_drawn(&key, draw)` draws a track whose parts mean something,
//! under the slider's own thumb.
//!
//! While the thumb is dragged or moved by keys, a tip over it shows the
//! value in the slider's format, on a surface of its own (`tip`), until a
//! second after the last change. The screen reader gets no tip, since it
//! reads the value already, and its own increments and settings show none.
//!
//! The screen reader reads the value in the person's formats and may
//! increment, decrement or set it. When a slider moves wrongly, compare
//! `Scale`'s tests with the range and the step the view gave; when it reads
//! wrongly, compare the node of its `accessibility` with the tests of this
//! module.

use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use dukui_platform::{Key, Named};
use dukui_render::color::Color;
use dukui_render::geometry::{Point, Rect, RoundedRect, Size, Vector};
use dukui_render::glyph::Antialias;
use dukui_render::painter::Shadow;
use dukui_render::stroke::StrokeStyle;
use dukui_text::{Laid, Numerals, TextStyle};
use dukui_tokens::Token;

use super::canvas::{CanvasCx, Drawn};
use super::look::{DIMMED, Shown, control_height, four_stops, from_start, two_stops};
use super::tip;
use crate::Text;
use crate::access::{self, Action, Role};
use crate::command::{Commands, SetsValue, Uses, label_message};
use crate::element::{Act, Element, ElementKind, IntoElement, Kind, MadeAt};
use crate::log;
use crate::render::{Paint, Painter};
use crate::widget::{
    AccessCx, AnyWidget, BuildCx, Constraints, Edge, Event, EventCx, Focus, Handled, KeyEvent,
    KeyPhase, LayoutCx, PaintCx, PointerButton, PointerEvent, PointerPhase, Surface, SurfaceKind,
    UpdateCx,
};
use crate::window_tree::env::{Direction, Env};

/// How wide a slider is when its parent gives it room to choose.
const NATURAL_WIDTH: f64 = 182.0;

/// The thickness of the track.
const TRACK: f64 = 5.0;

/// The thumb's diameter.
const THUMB: f64 = 13.0;

/// The mark's line under the track: its height, and how far below the
/// thumb it begins.
const MARK: f64 = 4.0;
const MARK_GAP: f64 = 1.0;

/// How near the mark a dragged thumb catches on it, on either side.
const CATCH: f64 = 5.0;

/// The room for the word at each end of the track, which a longer word
/// widens, and the gap between a word and the track. Sliders under one
/// another line up while their words fit.
const END: f64 = 42.0;
const END_GAP: f64 = 10.0;

/// How long the value's tip stays after the last change, and how far above
/// the thumb it floats.
const TIP_STAYS: Duration = Duration::from_secs(1);
const TIP_GAP: f64 = 2.0;

/// How the keys divide the range: a step is one hundredth of it, a page a
/// tenth.
const STEPS: f64 = 100.0;
const PAGES: f64 = 10.0;

mod sealed {
    use std::time::Duration;

    use crate::Text;
    use crate::format::{self, DurationStyle};

    /// What a slider needs of its value, which only the types below have.
    pub trait Position: Copy {
        /// The least a step may be, so a whole number never steps by a
        /// fraction.
        const LEAST_STEP: f64;

        /// The value as a place on the track's scale.
        fn position(self) -> f64;

        /// The value at `position`, rounded to what the type holds.
        fn at_position(position: f64) -> Self;

        /// The value at `position` as the screen reader says it.
        fn spoken(position: f64) -> Text {
            format::number(position)
        }
    }

    macro_rules! whole {
        ($($kind:ty),*) => {$(
            impl Position for $kind {
                const LEAST_STEP: f64 = 1.0;

                fn position(self) -> f64 {
                    self as f64
                }

                fn at_position(position: f64) -> $kind {
                    // A float converts by saturating, and NaN to zero.
                    position.round() as $kind
                }
            }
        )*};
    }

    macro_rules! fractional {
        ($($kind:ty),*) => {$(
            impl Position for $kind {
                const LEAST_STEP: f64 = 0.0;

                fn position(self) -> f64 {
                    f64::from(self)
                }

                fn at_position(position: f64) -> $kind {
                    position as $kind
                }
            }
        )*};
    }

    whole!(i8, i16, i32, i64, u8, u16, u32, u64);
    fractional!(f32, f64);

    impl Position for Duration {
        /// A nanosecond, the finest a `Duration` holds.
        const LEAST_STEP: f64 = 1e-9;

        fn position(self) -> f64 {
            self.as_secs_f64()
        }

        fn at_position(position: f64) -> Duration {
            Duration::try_from_secs_f64(position.max(0.0)).unwrap_or(Duration::MAX)
        }

        fn spoken(position: f64) -> Text {
            format::duration(Duration::at_position(position), DurationStyle::Spoken)
        }
    }
}

/// Marks the values a slider can hold: an integer, a float, or a `Duration`.
pub trait SliderValue: sealed::Position + PartialOrd + fmt::Debug + 'static {}

impl<V: sealed::Position + PartialOrd + fmt::Debug + 'static> SliderValue for V {}

/// What a slider spans and how far each key moves it, as places on the
/// track's scale.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Scale {
    low: f64,
    high: f64,
    /// A key's step, and the page's, both at least the value type's least.
    small: f64,
    page: f64,
    /// The step the view gave, which values snap to from `low`.
    grid: Option<f64>,
    /// The place of the mark, which values may have off the grid.
    mark: Option<f64>,
}

impl Scale {
    /// The scale of `low..=high`, with the view's `step` if it gave one;
    /// `least` is the least step the value's type holds.
    fn new(low: f64, high: f64, step: Option<f64>, least: f64) -> Scale {
        let span = high - low;
        let small = step.unwrap_or(span / STEPS).max(least);
        let page = (span / PAGES / small).round().max(1.0) * small;
        Scale { low, high, small, page, grid: step, mark: None }
    }

    /// How far along the track `position` is, from 0 to 1.
    fn fraction(&self, position: f64) -> f64 {
        let span = self.high - self.low;
        if span > 0.0 { ((position - self.low) / span).clamp(0.0, 1.0) } else { 0.0 }
    }

    /// The nearest place the slider may hold to `position`: on the step's
    /// grid when the view gave a step, and within the range.
    fn settle(&self, position: f64) -> f64 {
        if self.mark == Some(position) {
            return position;
        }
        let on_grid = match self.grid {
            Some(step) => self.low + ((position - self.low) / step).round() * step,
            None => position,
        };
        on_grid.clamp(self.low, self.high)
    }

    /// `position` moved up by `steps` of a key's step, or of a page's when
    /// `by_page`; down when `steps` is negative.
    fn moved(&self, position: f64, steps: f64, by_page: bool) -> f64 {
        let length = if by_page { self.page } else { self.small };
        self.settle(position + steps * length)
    }
}

/// A place on the track as the tip and the screen reader say it.
type Spoken = Rc<dyn Fn(f64) -> Text>;

/// A slider, as `slider(value, make)` makes it.
pub struct Slider<C, G, V> {
    value: V,
    command: G,
    range: Option<(V, V)>,
    step: Option<V>,
    page: Option<V>,
    mark: Option<V>,
    ends: Option<(Text, Text)>,
    value_shown: bool,
    said: Option<Spoken>,
    drawn: Option<Drawn>,
    /// Where the app's code made it.
    made: MadeAt,
    _commands: PhantomData<fn() -> C>,
}

/// Shows a slider at `value`. A change sends the command `make` gives for it.
///
/// # Panics
///
/// In a debug build, when `make` does more than place its argument in the
/// command's value field, naming the command; and, once it becomes an
/// element, when it has no range (neither `.range(..)` nor the command's),
/// a range that ends before it starts, or a step that is not a length.
#[track_caller]
pub fn slider<C, G, V>(value: V, make: impl Fn(V) -> G) -> Slider<C, G, V>
where
    G: Commands + SetsValue<V>,
    V: SliderValue,
{
    let command = make(value);
    if let Some(other) = different(value) {
        debug_assert!(
            command.clone().with_value(other) == make(other),
            "the `make` of the slider for {command:?} does more than place its argument in the \
             command's value field: it must make the same command for either value"
        );
    }
    Slider {
        value,
        command,
        range: None,
        step: None,
        page: None,
        mark: None,
        ends: None,
        value_shown: false,
        said: None,
        drawn: None,
        made: MadeAt::here(),
        _commands: PhantomData,
    }
}

/// A value of the type other than `value`, for the check of `make`; none
/// where a float is too large to tell its neighbors apart, or is NaN,
/// which makes no command equal to another.
fn different<V: SliderValue>(value: V) -> Option<V> {
    let position = value.position();
    if position.is_nan() {
        return None;
    }
    [position + 1.0, position - 1.0]
        .into_iter()
        .map(V::at_position)
        .find(|other| other.position() != position)
}

impl<C, G, V: SliderValue> Slider<C, G, V> {
    /// Spans `range` in place of the command's own: a seek bar's runs from
    /// zero to the length of the track playing. A `Duration` slider takes
    /// its range from here alone.
    #[must_use]
    pub fn range(mut self, range: RangeInclusive<V>) -> Slider<C, G, V> {
        self.range = Some(range.into_inner());
        self
    }

    /// Moves by `step` for each press of an arrow key, and keeps the value
    /// on the multiples of `step` from the start of the range, a click or
    /// a drag included, in place of the hundredth of the range.
    #[must_use]
    pub fn step(mut self, step: V) -> Slider<C, G, V> {
        self.step = Some(step);
        self
    }

    /// Moves by `page` for Page Up and Page Down, in place of a tenth of the
    /// range.
    #[must_use]
    pub fn page(mut self, page: V) -> Slider<C, G, V> {
        self.page = Some(page);
        self
    }

    /// Marks `value` with a small line under the track, such as the one the
    /// system is built with. A thumb dragged near it catches on it, also
    /// where the steps pass it by. One outside the range has no mark.
    #[must_use]
    pub fn mark(mut self, value: V) -> Slider<C, G, V> {
        self.mark = Some(value);
        self
    }

    /// Shows a word at each end of the track: `low` at its start and `high`
    /// at its end, such as "Small" and "Large".
    #[must_use]
    pub fn ends(mut self, low: impl Into<Text>, high: impl Into<Text>) -> Slider<C, G, V> {
        self.ends = Some((low.into(), high.into()));
        self
    }

    /// Shows the value after the track, as the screen reader reads it, for
    /// one the person sets by its number: "80%".
    #[must_use]
    pub fn value_shown(mut self) -> Slider<C, G, V> {
        self.value_shown = true;
        self
    }

    /// Reads a value as `said` gives it, in the tip over the thumb and to
    /// the screen reader, in place of the number in the person's formats:
    /// "40, as built".
    #[must_use]
    pub fn said(mut self, said: impl Fn(V) -> Text + 'static) -> Slider<C, G, V> {
        self.said = Some(Rc::new(move |position| said(V::at_position(position))));
        self
    }

    /// Draws the track with `draw` in place of the standard one, where its
    /// parts mean something of their own: the chapters of a film, or the
    /// part of it that is loaded. `draw` gets a canvas as high as the
    /// slider and as wide as the way of the thumb's middle, so what belongs
    /// to the value a third along the range is a third along the canvas,
    /// from the end in a right-to-left window. The thumb lies over it, and
    /// `draw` shows the mark. As for a canvas's `.redraw_when`, it is drawn
    /// again when `key` changes.
    #[must_use]
    pub fn track_drawn<K: PartialEq + Clone + 'static>(
        mut self,
        key: &K,
        draw: impl Fn(&mut Painter<'_>, &CanvasCx<'_, '_>) + 'static,
    ) -> Slider<C, G, V> {
        self.drawn = Some(Drawn::new(key, draw));
        self
    }
}

impl<C, G: Commands, V: SliderValue> Slider<C, G, V> {
    /// The scale the view asked for. A view that asks for none a slider
    /// can have is a bug in the app: the slider then holds its value
    /// where it is.
    fn spanned(&self) -> Scale {
        let position = self.value.position();
        let stuck = Scale::new(position, position, None, V::LEAST_STEP);
        let bounds = match self.range {
            Some((low, high)) => Some((low.position(), high.position())),
            None => self.command.value_range().map(|range| (*range.start(), *range.end())),
        };
        let Some((low, high)) = bounds else {
            log::bug(format_args!(
                "the slider for {:?} has no range: give it `.range(..)`, or a \
                 `#[command(range = ..)]` where its value is a number",
                self.command
            ));
            return stuck;
        };
        if !(low.is_finite() && high.is_finite() && low <= high) {
            log::bug(format_args!(
                "the slider for {:?} spans {low} to {high}, which is no range",
                self.command
            ));
            return stuck;
        }
        let step = self.step.map(sealed::Position::position).filter(|step| {
            let fits = *step > 0.0 && step.is_finite();
            if !fits {
                log::bug(format_args!(
                    "the slider for {:?} has the step {step}, which is no length",
                    self.command
                ));
            }
            fits
        });
        let mut scale = Scale::new(low, high, step, V::LEAST_STEP);
        if let Some(page) = self.page.map(sealed::Position::position) {
            scale.page = page.max(scale.small);
        }
        let mark = self.mark.map(sealed::Position::position);
        scale.mark = mark.filter(|mark| (low..=high).contains(mark));
        scale
    }
}

impl<C: Uses<G>, G: Commands + SetsValue<V>, V: SliderValue> IntoElement<C> for Slider<C, G, V> {
    fn into_element(self) -> Element<C> {
        let made = self.made;
        let route = C::route();
        let scale = self.spanned();
        let mut value = self.value.position();
        let mut command = self.command;
        // A NaN is the range's start, as for a meter. The command takes it
        // too: one holding NaN is the same as no other, itself included,
        // so its state could not be found.
        if value.is_nan() {
            value = scale.low;
            command = command.with_value(V::at_position(value));
        }
        let shown = Act::new(Rc::new(command.clone()), route);
        let send = move |position: f64| {
            let command = command.clone().with_value(V::at_position(position));
            Act::new(Rc::new(command), route)
        };
        let kind = SliderKind {
            value,
            scale,
            shown,
            send: Rc::new(send),
            normalize: |position| V::at_position(position).position(),
            ends: self.ends,
            value_shown: self.value_shown,
            spoken: self.said.unwrap_or_else(|| Rc::new(V::spoken)),
            drawn: self.drawn,
        };
        Element::new(Kind::Widget(Rc::new(kind)), Vec::new(), false).made(made)
    }
}

#[derive(Clone)]
pub(crate) struct SliderKind {
    value: f64,
    scale: Scale,
    /// The command made for the value that shows: it names the control.
    shown: Act,
    /// The command with the value at a place of the track.
    send: Rc<dyn Fn(f64) -> Act>,
    /// A place as the value type holds it: whole for an integer.
    normalize: fn(f64) -> f64,
    /// The words at the ends of the track.
    ends: Option<(Text, Text)>,
    /// Whether the value is after the track.
    value_shown: bool,
    /// A place as the tip and the screen reader say it.
    spoken: Spoken,
    /// What draws the track, where the standard one is not wanted.
    drawn: Option<Drawn>,
}

impl ElementKind for SliderKind {
    fn name(&self) -> &'static str {
        "slider"
    }

    fn form_label(&self) -> Option<Text> {
        Some(label_message(&*self.shown.command))
    }

    /// The command made for the value that shows, which the window asks
    /// whether it can run, and which a key bound to a value (`bind`)
    /// changes.
    fn command(&self) -> Option<&Act> {
        Some(&self.shown)
    }

    fn build(&self, cx: &mut BuildCx<'_>) -> Box<dyn AnyWidget> {
        Box::new(SliderWidget::new(self.clone(), cx.env))
    }
}

struct SliderWidget {
    kind: SliderKind,
    /// The command's first shortcut, as the screen reader says it.
    shortcut: Option<String>,
    shown: Shown,
    /// Whether the pointer is over the thumb.
    hot: bool,
    /// While the thumb is dragged: how far the pointer is from the thumb's
    /// middle, so the thumb does not jump to it.
    grab: Option<f64>,
    /// The value's tip, while it shows.
    tip: Option<Tip>,
    /// Changes whenever the tip does, for the window to show it again.
    tip_version: u64,
    /// The size the slider was laid out in, and the way it reads, which say
    /// where the thumb is.
    size: Size,
    direction: Direction,
    /// The words at the ends as they were laid out.
    ends: Option<(Arc<Laid>, Arc<Laid>)>,
    /// The value after the track, and the room that the widest one takes.
    number: Option<(Arc<Laid>, f64)>,
}

/// The tip over the thumb.
struct Tip {
    /// The value the thumb was last sent to.
    value: f64,
    /// When the tip goes, on the window's clock.
    until: Duration,
}

impl SliderWidget {
    fn new(kind: SliderKind, env: &Env) -> SliderWidget {
        let mut widget = SliderWidget {
            kind,
            shortcut: None,
            shown: Shown { available: true, reason: None },
            hot: false,
            grab: None,
            tip: None,
            tip_version: 0,
            size: Size::default(),
            direction: Direction::LeftToRight,
            ends: None,
            number: None,
        };
        widget.read(env);
        widget
    }

    fn read(&mut self, env: &Env) {
        self.shortcut = env.spoken_shortcut(&*self.kind.shown.command);
        self.shown = Shown::of(env, &self.kind.shown);
    }

    /// How much of each side of the widget the word there takes.
    fn beside(&self) -> f64 {
        self.ends.as_ref().map_or(0.0, |(low, high)| {
            low.size().width.max(high.size().width).ceil().max(END) + END_GAP
        })
    }

    /// How much of the widget's end what is after the track takes: the word
    /// there and the value.
    fn after(&self) -> f64 {
        self.beside() + self.number.as_ref().map_or(0.0, |(_, room)| room + END_GAP)
    }

    /// The room that the track has in a widget `width` wide.
    fn track(&self, width: f64) -> f64 {
        (width - self.beside() - self.after()).max(0.0)
    }

    /// Where the thumb's middle is from the start edge of a widget `width`
    /// wide.
    fn along(&self, width: f64) -> f64 {
        self.along_at(self.kind.value, width)
    }

    /// Where the thumb's middle is from the start edge of a widget `width`
    /// wide when the slider holds `value`.
    fn along_at(&self, value: f64, width: f64) -> f64 {
        let travel = (self.track(width) - THUMB).max(0.0);
        self.beside() + THUMB / 2.0 + self.kind.scale.fraction(value) * travel
    }

    /// Where the thumb's middle is from the widget's left edge, in a
    /// widget `width` wide that reads in `direction`.
    fn thumb_middle(&self, width: f64, direction: Direction) -> f64 {
        let along = self.along(width);
        match direction {
            Direction::LeftToRight => along,
            Direction::RightToLeft => width - along,
        }
    }

    /// The place on the track whose thumb has its middle `x` from the
    /// widget's left edge.
    fn place_at(&self, x: f64, width: f64, direction: Direction) -> f64 {
        let along = match direction {
            Direction::LeftToRight => x,
            Direction::RightToLeft => width - x,
        };
        let scale = &self.kind.scale;
        if let Some(mark) = scale.mark
            && (along - self.along_at(mark, width)).abs() <= CATCH
        {
            return mark;
        }
        let travel = self.track(width) - THUMB;
        let from = along - self.beside() - THUMB / 2.0;
        let fraction = if travel > 0.0 { (from / travel).clamp(0.0, 1.0) } else { 0.0 };
        scale.low + fraction * (scale.high - scale.low)
    }

    /// Sends the command for `wanted`, as the nearest place the slider may
    /// hold, unless the slider is there already. Returns the place it sent.
    fn go_to(&self, cx: &mut EventCx<'_>, wanted: f64) -> Option<f64> {
        let place = (self.kind.normalize)(self.kind.scale.settle(wanted));
        // A drag may outlast the command's being able to run.
        if !self.shown.available || place == self.kind.value {
            return None;
        }
        cx.send_edit((self.kind.send)(place));
        Some(place)
    }

    /// `go_to` for the pointer and the keys: the value's tip shows the place
    /// the thumb went to, for a second.
    fn move_to(&mut self, cx: &mut EventCx<'_>, wanted: f64) {
        let Some(value) = self.go_to(cx, wanted) else { return };
        let stays = crate::system::accessibility().timeout(TIP_STAYS);
        self.tip = Some(Tip { value, until: cx.now().saturating_add(stays) });
        self.tip_version += 1;
        cx.repaint();
    }

    fn pointer(&mut self, cx: &mut EventCx<'_>, pointer: &PointerEvent) -> Handled {
        if pointer.button().is_some_and(|button| button != PointerButton::Primary) {
            return Handled::No;
        }
        let (width, direction) = (cx.size().width, cx.direction());
        let x = pointer.position().x;
        let middle = self.thumb_middle(width, direction);
        let over_thumb = (x - middle).abs() <= THUMB / 2.0;
        let (hot, grab) = (self.hot, self.grab);
        match pointer.phase() {
            PointerPhase::Enter | PointerPhase::Move => match self.grab {
                Some(grab) => self.move_to(cx, self.place_at(x - grab, width, direction)),
                None => self.hot = over_thumb,
            },
            PointerPhase::Down if self.shown.available => {
                self.hot = over_thumb;
                self.grab = Some(if over_thumb { x - middle } else { 0.0 });
                if !over_thumb {
                    self.move_to(cx, self.place_at(x, width, direction));
                }
            }
            PointerPhase::Up => {
                self.hot = over_thumb;
                self.grab = None;
            }
            // A contact the system took back leaves the value where it was
            // last sent.
            PointerPhase::Leave | PointerPhase::Cancel => {
                self.hot = false;
                self.grab = None;
            }
            PointerPhase::Down | PointerPhase::Scroll | PointerPhase::PenGesture => {}
        }
        if (hot, grab.is_some()) != (self.hot, self.grab.is_some()) {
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
        let Key::Named(named) = key.key() else { return Handled::No };
        let (scale, value) = (&self.kind.scale, self.kind.value);
        let forward = match cx.direction() {
            Direction::LeftToRight => Named::Right,
            Direction::RightToLeft => Named::Left,
        };
        let wanted = match *named {
            Named::Up => scale.moved(value, 1.0, false),
            Named::Down => scale.moved(value, -1.0, false),
            Named::Right | Named::Left if *named == forward => scale.moved(value, 1.0, false),
            Named::Right | Named::Left => scale.moved(value, -1.0, false),
            Named::PageUp => scale.moved(value, 1.0, true),
            Named::PageDown => scale.moved(value, -1.0, true),
            Named::Home => scale.low,
            Named::End => scale.high,
            _ => return Handled::No,
        };
        self.move_to(cx, wanted);
        Handled::Yes
    }

    fn act(&self, cx: &mut EventCx<'_>, action: &Action) -> Handled {
        let (scale, value) = (&self.kind.scale, self.kind.value);
        let wanted = match action {
            Action::Increment => scale.moved(value, 1.0, false),
            Action::Decrement => scale.moved(value, -1.0, false),
            Action::SetValue(wanted) => *wanted,
            _ => return Handled::No,
        };
        self.go_to(cx, wanted);
        Handled::Yes
    }
}

impl AnyWidget for SliderWidget {
    fn update(&mut self, element: &dyn ElementKind, cx: &mut UpdateCx<'_>) {
        let element: &dyn Any = element;
        let Some(kind) = element.downcast_ref::<SliderKind>() else { return };
        let (available, reason) = (self.shown.available, self.shown.reason.clone());
        let changed = kind.value != self.kind.value || kind.scale != self.kind.scale;
        let renamed = !names_the_same(&kind.shown, &self.kind.shown)
            || (kind.spoken)(kind.value) != (self.kind.spoken)(kind.value);
        let reworded = kind.ends != self.kind.ends || kind.value_shown != self.kind.value_shown;
        let redrawn = !Drawn::same(kind.drawn.as_ref(), self.kind.drawn.as_ref());
        self.kind = kind.clone();
        self.read(cx.env);
        if redrawn {
            cx.repaint();
        }
        if reworded || (changed || renamed) && self.kind.value_shown {
            cx.relayout();
        }
        if changed || available != self.shown.available {
            cx.repaint();
            cx.accessibility_changed();
        } else if renamed || reason != self.shown.reason {
            cx.accessibility_changed();
        }
    }

    fn layout(&mut self, cx: &mut LayoutCx<'_>, room: Constraints) -> Size {
        let height = control_height(cx.inherited.tokens, cx.control_size());
        let small = TextStyle::caption();
        let ends = self.kind.ends.as_ref();
        self.ends = ends.map(|(low, high)| {
            let (low, high) = (cx.env().text(low), cx.env().text(high));
            (cx.line(&low, &small, None), cx.line(&high, &small, None))
        });
        self.number = self.kind.value_shown.then(|| {
            let style = TextStyle::body().numerals(Numerals::Tabular);
            let line = |value| {
                let words = cx.env().text(&(self.kind.spoken)(value));
                cx.line(&words, &style, None)
            };
            let Scale { low, high, mark, .. } = self.kind.scale;
            let shown = line(self.kind.value);
            // The mark's words may be longer than those of both ends: "40, as
            // built".
            let steady = [Some(low), Some(high), mark].into_iter().flatten();
            let room = steady
                .fold(shown.size().width, |widest, value| widest.max(line(value).size().width));
            let room = room.ceil();
            (shown, room)
        });
        let natural = NATURAL_WIDTH + self.beside() + self.after();
        let size = room.fit(Size::new(natural, height));
        self.size = size;
        self.direction = cx.inherited.direction;
        size
    }

    fn paint(&self, cx: &mut PaintCx<'_>, painter: &mut Painter<'_>) {
        let bounds = cx.bounds();
        let dim = if self.shown.available { 1.0 } else { DIMMED };
        painter.opacity(dim, |painter| {
            let along = self.along(bounds.width());
            self.paint_ends(cx, painter, bounds);
            let (beside, width) = (self.beside(), self.track(bounds.width()));
            let left = from_start(bounds, cx.direction(), beside, width);
            let track =
                Rect::new(Point::new(left, bounds.top()), Size::new(width, bounds.height()));
            if let Some(drawn) = &self.kind.drawn {
                let way = Size::new((width - THUMB).max(0.0), bounds.height());
                let corner = Point::new(left + THUMB / 2.0, bounds.top());
                drawn.paint(cx, painter, Rect::new(corner, way));
            } else {
                SliderWidget::paint_track(cx, painter, track, along - beside);
                self.paint_mark(cx, painter, bounds);
            }
            self.paint_thumb(cx, painter, bounds, along);
        });
    }

    fn focus(&self) -> Focus {
        if self.shown.available { Focus::Stop } else { Focus::None }
    }

    fn wants_window(&self) -> bool {
        true
    }

    fn surface(&self) -> Option<Surface> {
        let tip = self.tip.as_ref()?;
        let along = self.along_at(tip.value, self.size.width);
        let middle = match self.direction {
            Direction::LeftToRight => along,
            Direction::RightToLeft => self.size.width - along,
        };
        let top = ((self.size.height - THUMB) / 2.0).round();
        let thumb = Rect::new(
            Point::new(middle - THUMB / 2.0, top - TIP_GAP),
            Size::new(THUMB, THUMB + TIP_GAP),
        );
        Some(Surface {
            content: tip::tip((self.kind.spoken)(tip.value)),
            version: self.tip_version,
            kind: SurfaceKind::Popup {
                anchor: Some(thumb),
                anchor_edge: Edge::Top,
                gravity: Edge::Top,
                offset: (0.0, 0.0),
                grab: false,
                pointer: false,
            },
        })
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
            Event::Pointer(pointer) => self.pointer(cx, pointer),
            Event::Key(key) => self.key(cx, key),
            Event::Action(action) => self.act(cx, action),
            _ => Handled::No,
        }
    }

    fn accessibility(&self, _cx: &AccessCx, node: &mut access::Node) {
        let (value, scale) = (self.kind.value, &self.kind.scale);
        node.set_role(Role::Slider);
        node.name_by_command(&*self.kind.shown.command);
        node.set_value(value, scale.low..=scale.high);
        node.set_value_text((self.kind.spoken)(value));
        if let Some(keys) = &self.shortcut {
            node.set_shortcut(keys.clone());
        }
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

/// Whether two commands made for a slider's values are the one command: the
/// same but for the value.
fn names_the_same(one: &Act, other: &Act) -> bool {
    one.route == other.route
        && (one.command.same(&*other.command) || one.command.same_but_value(&*other.command))
}

impl SliderWidget {
    /// Draws the track, filled with the slider's blue from the start edge
    /// to the thumb's middle, `along` from the start edge.
    fn paint_track(cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, along: f64) {
        let high = cx.high_contrast();
        let top = bounds.top() + ((bounds.height() - TRACK) / 2.0).round();
        let track = Rect::new(Point::new(bounds.left(), top), Size::new(bounds.width(), TRACK));
        let outline = RoundedRect::new(track, TRACK / 2.0);
        painter.fill(
            &outline,
            two_stops(&track, cx.color(Token::Sunken), cx.color(Token::Background)),
        );
        let left = from_start(bounds, cx.direction(), 0.0, along);
        let filled = Rect::new(Point::new(left, top), Size::new(along, TRACK));
        let (first, last) = (cx.color_named("slider.fill.1"), cx.color_named("slider.fill.2"));
        let paint: Paint = if high { first.into() } else { two_stops(&filled, first, last).into() };
        painter.clip(&outline, |painter| painter.fill(&filled, paint));
        let line = if high { Token::Text } else { Token::Border };
        painter.stroke(
            &RoundedRect::new(track.inset(0.5), (TRACK - 1.0) / 2.0),
            cx.color(line),
            &StrokeStyle::new(1.0),
        );
    }

    /// Draws the words at the ends of the track, each beside it, and the
    /// value after them.
    fn paint_ends(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        let mut write = |word: &Laid, start: f64| {
            let left = from_start(bounds, cx.direction(), start, word.size().width);
            let top = bounds.top() + ((bounds.height() - word.size().height) / 2.0).round();
            word.paint(painter, Point::new(left, top), cx.color(Token::Muted), Antialias::Gray);
        };
        if let Some((low, high)) = &self.ends {
            write(low, self.beside() - END_GAP - low.size().width);
            write(high, bounds.width() - self.after() + END_GAP);
        }
        if let Some((number, room)) = &self.number {
            write(number, bounds.width() - room);
        }
    }

    /// Draws the mark's line under the track.
    fn paint_mark(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect) {
        let Some(mark) = self.kind.scale.mark else { return };
        let along = self.along_at(mark, bounds.width()).floor();
        let left = from_start(bounds, cx.direction(), along, 1.0);
        let thumb = bounds.top() + ((bounds.height() - THUMB) / 2.0).round();
        let line = Rect::new(Point::new(left, thumb + THUMB + MARK_GAP), Size::new(1.0, MARK));
        painter.fill(&line, cx.color(Token::Muted));
    }

    /// Draws the thumb with its middle `along` from the start edge: lit
    /// under the pointer, and pressed while it is dragged.
    fn paint_thumb(&self, cx: &PaintCx<'_>, painter: &mut Painter<'_>, bounds: Rect, along: f64) {
        let high = cx.high_contrast();
        let held = self.grab.is_some();
        let hot = self.hot && self.shown.available;
        let left = from_start(bounds, cx.direction(), along - THUMB / 2.0, THUMB);
        let top = bounds.top() + ((bounds.height() - THUMB) / 2.0).round();
        let thumb = Rect::new(Point::new(left, top), Size::new(THUMB, THUMB));
        let outline = RoundedRect::new(thumb, THUMB / 2.0);
        let border = match (held, hot) {
            (true, _) => "button.pressed.border",
            (false, true) => "button.hover.border",
            (false, false) => "slider.thumb.border",
        };
        if held || hot {
            let glow = cx.color_named(border).with_alpha(0.35);
            painter.shadow(&outline, &Shadow::new(Vector::new(0.0, 0.0), 3.0, glow));
        }
        painter.shadow(
            &outline,
            &Shadow::new(Vector::new(0.0, 1.0), 2.0, Color::rgb8(0, 0, 0).with_alpha(0.3)),
        );
        if high {
            painter.fill(&outline, cx.color_named("slider.thumb.1"));
        } else if held {
            let colors =
                ["button.pressed.1", "button.pressed.2", "button.pressed.3", "button.pressed.4"]
                    .map(|name| cx.color_named(name));
            painter.fill(&outline, four_stops(&thumb, colors));
        } else {
            let (first, last) =
                (cx.color_named("slider.thumb.1"), cx.color_named("slider.thumb.2"));
            painter.fill(&outline, two_stops(&thumb, first, last));
        }
        let line = if high { 2.0 } else { 1.0 };
        painter.stroke(
            &RoundedRect::new(thumb.inset(line / 2.0), THUMB / 2.0 - line / 2.0),
            cx.color_named(border),
            &StrokeStyle::new(line),
        );
    }
}

#[cfg(test)]
mod tests;
