// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Pointer events (section 16.3 of the design): one model for a mouse, a
//! touchpad, a touch screen and a pen, read through methods, and the
//! events of a drawing tablet's pad.
//!
//! What a device does not report is `None`, so an app never mistakes a
//! mouse for a pen pressed at zero. The host fills an event through
//! [`PointerEvent::builder`] and its setters from what the platform says.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use dukui_platform::Modifiers;

use crate::layout::{Point, Size, Vector};
use crate::window_tree::env::Direction;

/// Tells which pointer an event is about: each finger on a touch screen is its own, from the touch
/// to the lift.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PointerId(u64);

impl PointerId {
    /// The pointer the person moves with a mouse or a touchpad.
    pub(crate) const MAIN: PointerId = PointerId(0);

    /// The pointer of a contact the platform numbers `number`.
    pub(crate) fn contact(number: u64) -> PointerId {
        PointerId(number)
    }
}

/// Names the kind of device a pointer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PointerKind {
    /// A mouse.
    Mouse,
    /// A touchpad.
    Touchpad,
    /// A finger on a touch screen.
    Touch,
    /// A pen.
    Pen,
}

/// Says what a pointer did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PointerPhase {
    /// It came onto the window.
    Enter,
    /// A button went down, or a finger or a pen touched.
    Down,
    /// It moved.
    Move,
    /// The last button lifted, or a finger or a pen left the screen.
    Up,
    /// It left the window.
    Leave,
    /// The system took the contact back: a palm, or a gesture of its own.
    Cancel,
    /// A wheel or a touchpad scrolled.
    Scroll,
    /// A pen's own double tap or squeeze, where the pen reports one.
    PenGesture,
}

/// Names a button of a mouse, a touchpad or a pen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum PointerButton {
    /// The primary button, usually the left; a touch or a pen's tip.
    Primary,
    /// The secondary button, usually the right.
    Secondary,
    /// The middle button, or a pressed wheel.
    Middle,
    /// The back button of a mouse with side buttons.
    Back,
    /// The forward button.
    Forward,
    /// A pen's barrel button, counted from 1.
    Barrel(u8),
    /// Another button, by its code (radix-input(2)).
    Other(u32),
}

impl From<dukui_platform::Button> for PointerButton {
    fn from(button: dukui_platform::Button) -> PointerButton {
        use dukui_platform::Button;
        match button {
            Button::Primary => PointerButton::Primary,
            Button::Secondary => PointerButton::Secondary,
            Button::Middle => PointerButton::Middle,
            Button::Back => PointerButton::Back,
            Button::Forward => PointerButton::Forward,
            Button::Other(code) => PointerButton::Other(code),
        }
    }
}

impl PointerButton {
    /// The platform's button: a pen's barrel has what the second and the
    /// third button of a mouse do.
    fn to_platform(self) -> dukui_platform::Button {
        use dukui_platform::Button;
        match self {
            PointerButton::Primary => Button::Primary,
            PointerButton::Secondary | PointerButton::Barrel(1) => Button::Secondary,
            PointerButton::Middle | PointerButton::Barrel(_) => Button::Middle,
            PointerButton::Back => Button::Back,
            PointerButton::Forward => Button::Forward,
            PointerButton::Other(code) => Button::Other(code),
        }
    }
}

/// Holds the buttons that are down.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PointerButtons(Vec<PointerButton>);

impl PointerButtons {
    /// Whether `button` is held.
    #[must_use]
    pub fn contains(&self, button: PointerButton) -> bool {
        self.0.contains(&button)
    }

    /// The buttons held.
    pub fn iter(&self) -> impl Iterator<Item = PointerButton> + '_ {
        self.0.iter().copied()
    }

    /// The buttons `held`, each once.
    pub(crate) fn of(held: &[PointerButton]) -> PointerButtons {
        let mut buttons = PointerButtons::default();
        for button in held {
            if !buttons.contains(*button) {
                buttons.0.push(*button);
            }
        }
        buttons
    }
}

/// Holds a pen's lean from upright, as angles along x and y in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tilt {
    /// The angle along x.
    pub x: f32,
    /// The angle along y.
    pub y: f32,
}

/// Names the tool in use, as the tablet protocol does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Tool {
    /// A pen.
    Pen,
    /// The pen's other end, or an eraser tool.
    Eraser,
    /// A brush.
    Brush,
    /// A pencil.
    Pencil,
    /// An airbrush.
    Airbrush,
    /// A tablet's mouse.
    Mouse,
    /// A tablet's puck.
    Lens,
}

/// Names a gesture that a pen reports itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum PenGesture {
    /// A double tap of the pen's side.
    DoubleTap,
    /// A squeeze of the pen.
    Squeeze,
}

/// Holds one report of a pointer, as `coalesced` and `predicted` hold them: a pen reports many
/// points between frames, and a gaming mouse more.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerSample {
    position: Point,
    pressure: Option<f32>,
    tilt: Option<Tilt>,
    movement: Vector,
    time: u64,
}

impl PointerSample {
    /// A sample at `position` at `time`, in microseconds, with nothing else
    /// reported.
    pub(crate) fn new(position: Point, time: u64) -> PointerSample {
        PointerSample {
            position,
            pressure: None,
            tilt: None,
            movement: Vector::new(0.0, 0.0),
            time,
        }
    }

    /// The sample with its `pressure`, from 0 to 1.
    pub(crate) fn pressure_of(mut self, pressure: f32) -> PointerSample {
        self.pressure = Some(pressure);
        self
    }

    /// The sample with its pen's `tilt`.
    pub(crate) fn tilt_of(mut self, tilt: Tilt) -> PointerSample {
        self.tilt = Some(tilt);
        self
    }

    /// The sample with how far the pointer moved since the report before.
    pub(crate) fn moved(mut self, movement: Vector) -> PointerSample {
        self.movement = movement;
        self
    }

    /// Where the pointer was, as [`PointerEvent::position`] says.
    #[must_use]
    pub fn position(&self) -> Point {
        self.position
    }

    /// The pressure, from 0 to 1, for a device that reports it.
    #[must_use]
    pub fn pressure(&self) -> Option<f32> {
        self.pressure
    }

    /// A pen's lean, for a device that reports it.
    #[must_use]
    pub fn tilt(&self) -> Option<Tilt> {
        self.tilt
    }

    /// How far the pointer moved since the report before.
    #[must_use]
    pub fn movement(&self) -> Vector {
        self.movement
    }

    /// When it happened, in microseconds on the clock frames use.
    #[must_use]
    pub fn time(&self) -> u64 {
        self.time
    }
}

/// Holds a pointer's event, in logical pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct PointerEvent {
    pointer: PointerId,
    kind: PointerKind,
    phase: PointerPhase,
    position: Point,
    button: Option<PointerButton>,
    buttons: PointerButtons,
    modifiers: Modifiers,
    pressure: Option<f32>,
    tangential_pressure: Option<f32>,
    tilt: Option<Tilt>,
    twist: Option<f32>,
    hover_distance: Option<f32>,
    contact: Option<Size>,
    tool: Option<Tool>,
    tool_id: Option<u64>,
    pen_gesture: Option<PenGesture>,
    time: u64,
    movement: Vector,
    raw_movement: Vector,
    scroll: Option<ScrollDelta>,
    coalesced: Vec<PointerSample>,
    predicted: Vec<PointerSample>,
    size: Size,
    direction: Direction,
}

impl PointerEvent {
    /// An event of the main pointer of `kind`, with nothing reported but
    /// where and when. `time` is kept in microseconds.
    pub(crate) fn builder(
        kind: PointerKind,
        phase: PointerPhase,
        position: Point,
        time: Duration,
    ) -> PointerEvent {
        PointerEvent {
            pointer: PointerId::MAIN,
            kind,
            phase,
            position,
            button: None,
            buttons: PointerButtons::default(),
            modifiers: Modifiers::default(),
            pressure: None,
            tangential_pressure: None,
            tilt: None,
            twist: None,
            hover_distance: None,
            contact: None,
            tool: None,
            tool_id: None,
            pen_gesture: None,
            time: u64::try_from(time.as_micros()).unwrap_or(u64::MAX),
            movement: Vector::new(0.0, 0.0),
            raw_movement: Vector::new(0.0, 0.0),
            scroll: None,
            coalesced: Vec::new(),
            predicted: Vec::new(),
            size: Size::default(),
            direction: Direction::default(),
        }
    }

    /// The event of the pointer for `scroll`, where it was made.
    pub(crate) fn of_scroll(scroll: ScrollDelta) -> PointerEvent {
        let kind = if scroll.precise { PointerKind::Touchpad } else { PointerKind::Mouse };
        let event = PointerEvent::builder(kind, PointerPhase::Scroll, scroll.position, scroll.time);
        PointerEvent { scroll: Some(scroll), modifiers: scroll.modifiers, ..event }
    }

    /// The event for the pointer `pointer`.
    pub(crate) fn of_pointer(mut self, pointer: PointerId) -> PointerEvent {
        self.pointer = pointer;
        self
    }

    /// The event for the press or release of `button`, with `held` the
    /// buttons down after it.
    pub(crate) fn of_button(mut self, button: PointerButton, held: &[PointerButton]) -> Self {
        self.button = Some(button);
        self.buttons = PointerButtons::of(held);
        self
    }

    /// The event with `held` the buttons down as it came.
    pub(crate) fn with_buttons(mut self, held: &[PointerButton]) -> PointerEvent {
        self.buttons = PointerButtons::of(held);
        self
    }

    /// The event with the modifiers held.
    pub(crate) fn with_modifiers(mut self, modifiers: Modifiers) -> PointerEvent {
        self.modifiers = modifiers;
        self
    }

    /// The event with the pressure and the pen's tilt, twist and tangential
    /// pressure that the device reports.
    pub(crate) fn with_pen(
        mut self,
        pressure: Option<f32>,
        tangential_pressure: Option<f32>,
        tilt: Option<Tilt>,
        twist: Option<f32>,
    ) -> PointerEvent {
        self.pressure = pressure;
        self.tangential_pressure = tangential_pressure;
        self.tilt = tilt;
        self.twist = twist;
        self
    }

    /// The event with how far a pen hovers above the screen.
    pub(crate) fn hovering_at(mut self, distance: f32) -> PointerEvent {
        self.hover_distance = Some(distance);
        self
    }

    /// The event with the size of a finger's contact.
    pub(crate) fn with_contact(mut self, contact: Size) -> PointerEvent {
        self.contact = Some(contact);
        self
    }

    /// The event with the tool in use and its serial number, if it has one.
    pub(crate) fn with_tool(mut self, tool: Tool, id: Option<u64>) -> PointerEvent {
        self.tool = Some(tool);
        self.tool_id = id;
        self
    }

    /// The event for a pen's `gesture`.
    pub(crate) fn of_gesture(mut self, gesture: PenGesture) -> PointerEvent {
        self.pen_gesture = Some(gesture);
        self
    }

    /// The event with how far the pointer moved, as it moves and as the
    /// device counted it.
    pub(crate) fn with_movement(mut self, movement: Vector, raw: Vector) -> PointerEvent {
        self.movement = movement;
        self.raw_movement = raw;
        self
    }

    /// The event with the reports since the last event and the points the
    /// pointer will most likely reach.
    pub(crate) fn with_samples(
        mut self,
        coalesced: Vec<PointerSample>,
        predicted: Vec<PointerSample>,
    ) -> PointerEvent {
        self.coalesced = coalesced;
        self.predicted = predicted;
        self
    }

    /// What the platform's mouse would have done, for a widget that hands
    /// the event on to another program: a contact that the system took back
    /// left. None for a pen's own gesture, which a mouse has not.
    #[must_use]
    pub fn to_platform(&self) -> Option<dukui_platform::PointerKind> {
        use dukui_platform::PointerKind as Platform;
        let press =
            |pressed| Some(Platform::Button { button: self.button?.to_platform(), pressed });
        match self.phase {
            PointerPhase::Enter => Some(Platform::Enter),
            PointerPhase::Move => Some(Platform::Move),
            PointerPhase::Down => press(true),
            PointerPhase::Up => press(false),
            PointerPhase::Leave | PointerPhase::Cancel => Some(Platform::Leave),
            PointerPhase::Scroll | PointerPhase::PenGesture => None,
        }
    }

    /// Which pointer.
    #[must_use]
    pub fn pointer(&self) -> PointerId {
        self.pointer
    }

    /// The kind of device.
    #[must_use]
    pub fn kind(&self) -> PointerKind {
        self.kind
    }

    /// What it did.
    #[must_use]
    pub fn phase(&self) -> PointerPhase {
        self.phase
    }

    /// Where the pointer is: in the window as the window gets it, and in a
    /// widget from its top-left corner as the layout placed it.
    #[must_use]
    pub fn position(&self) -> Point {
        self.position
    }

    /// The size of the widget that gets the event, such as a canvas: its
    /// `position` is from `(0, 0)` to this while the pointer is over it.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }

    /// Which way the text around that widget runs, for one whose places
    /// begin at the right in a right-to-left language.
    #[must_use]
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// The button that went down or up, for [`PointerPhase::Down`] and
    /// [`PointerPhase::Up`] of a button.
    #[must_use]
    pub fn button(&self) -> Option<PointerButton> {
        self.button
    }

    /// The buttons held, a pen's barrel buttons among them.
    #[must_use]
    pub fn buttons(&self) -> &PointerButtons {
        &self.buttons
    }

    /// The modifiers held.
    #[must_use]
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// The pressure from 0 to 1, for a pen or a touch screen that reports
    /// it.
    #[must_use]
    pub fn pressure(&self) -> Option<f32> {
        self.pressure
    }

    /// An airbrush's wheel, from -1 to 1.
    #[must_use]
    pub fn tangential_pressure(&self) -> Option<f32> {
        self.tangential_pressure
    }

    /// A pen's lean from upright.
    #[must_use]
    pub fn tilt(&self) -> Option<Tilt> {
        self.tilt
    }

    /// A pen's turn about its own axis, in degrees.
    #[must_use]
    pub fn twist(&self) -> Option<f32> {
        self.twist
    }

    /// How far above the screen a hovering pen is, from 0 (touching) to 1
    /// (as far as the screen can tell).
    #[must_use]
    pub fn hover_distance(&self) -> Option<f32> {
        self.hover_distance
    }

    /// The size of a finger's contact, as the axes of an ellipse.
    #[must_use]
    pub fn contact(&self) -> Option<Size> {
        self.contact
    }

    /// The tool in use.
    #[must_use]
    pub fn tool(&self) -> Option<Tool> {
        self.tool
    }

    /// The tool's serial number, where it has one, so a drawing app keeps
    /// a brush for each pen the person owns.
    #[must_use]
    pub fn tool_id(&self) -> Option<u64> {
        self.tool_id
    }

    /// The gesture of a [`PointerPhase::PenGesture`] event.
    #[must_use]
    pub fn pen_gesture(&self) -> Option<PenGesture> {
        self.pen_gesture
    }

    /// How far a wheel or a touchpad scrolled, of a [`PointerPhase::Scroll`]
    /// event.
    #[must_use]
    pub fn scroll(&self) -> Option<ScrollDelta> {
        self.scroll
    }

    /// When it happened, in microseconds on the clock frames use.
    #[must_use]
    pub fn time(&self) -> u64 {
        self.time
    }

    /// How far a mouse or touchpad moved since the last event, as the
    /// pointer moves.
    #[must_use]
    pub fn movement(&self) -> Vector {
        self.movement
    }

    /// How far it moved as the device counted it, before the system's
    /// acceleration.
    #[must_use]
    pub fn raw_movement(&self) -> Vector {
        self.raw_movement
    }

    /// Every report since the last event, each with its position,
    /// pressure, tilt, movement and time, so a stroke keeps its detail.
    #[must_use]
    pub fn coalesced(&self) -> &[PointerSample] {
        &self.coalesced
    }

    /// The points the pointer will most likely reach by the time the frame
    /// shows, from its recent motion.
    #[must_use]
    pub fn predicted(&self) -> &[PointerSample] {
        &self.predicted
    }

    /// The same event with the pointer at `position`, and its samples as far
    /// from there as they were.
    pub(crate) fn at(self, position: Point) -> PointerEvent {
        let by = position - self.position;
        self.placed(|point| Some(point + by))
    }

    /// The same event with the pointer and its samples where `place` has
    /// each, and moved as far as it did there: twice as far in an element
    /// shown at half its size.
    pub(crate) fn placed(mut self, place: impl Fn(Point) -> Option<Point>) -> PointerEvent {
        let moved = |to: Point, by: Vector| Some(place(to)? - place(to - by)?);
        self.movement = moved(self.position, self.movement).unwrap_or(self.movement);
        for sample in self.coalesced.iter_mut().chain(&mut self.predicted) {
            sample.movement = moved(sample.position, sample.movement).unwrap_or(sample.movement);
            sample.position = place(sample.position).unwrap_or(sample.position);
        }
        self.position = place(self.position).unwrap_or(self.position);
        self
    }

    /// Says that it is for a widget of `size`, whose text runs in `direction`.
    pub(crate) fn is_for(&mut self, size: Size, direction: Direction) {
        (self.size, self.direction) = (size, direction);
    }

    fn samples_mut(&mut self) -> impl Iterator<Item = &mut PointerSample> {
        self.coalesced.iter_mut().chain(&mut self.predicted)
    }

    /// The same event at `time`, for a test whose clock is another.
    #[cfg(feature = "testing")]
    pub(crate) fn stamped(mut self, time: Duration) -> PointerEvent {
        let time = u64::try_from(time.as_micros()).unwrap_or(u64::MAX);
        let before = std::mem::replace(&mut self.time, time);
        for sample in self.samples_mut() {
            sample.time = sample.time.wrapping_sub(before).wrapping_add(time);
        }
        self
    }
}

/// Where in a scroll the fingers are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ScrollPhase {
    /// The fingers touched down and began to move.
    Begin,
    /// The fingers move, or a wheel turns.
    Update,
    /// The fingers lifted.
    End,
    /// The system coasts after a flick.
    Momentum,
}

impl From<dukui_platform::ScrollPhase> for ScrollPhase {
    fn from(phase: dukui_platform::ScrollPhase) -> ScrollPhase {
        use dukui_platform::ScrollPhase as Platform;
        match phase {
            Platform::Begin => ScrollPhase::Begin,
            Platform::Update => ScrollPhase::Update,
            Platform::End => ScrollPhase::End,
        }
    }
}

/// A scroll by a wheel or a touchpad, in logical pixels: right and down are
/// positive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollDelta {
    position: Point,
    delta: Vector,
    precise: bool,
    phase: ScrollPhase,
    time: Duration,
    modifiers: Modifiers,
}

impl ScrollDelta {
    /// A scroll by `delta` at `position`, `precise` for a touchpad or a
    /// high-resolution wheel.
    pub(crate) fn new(
        position: Point,
        delta: Vector,
        precise: bool,
        phase: ScrollPhase,
        time: Duration,
    ) -> ScrollDelta {
        ScrollDelta { position, delta, precise, phase, time, modifiers: Modifiers::default() }
    }

    /// The same scroll with `modifiers` held.
    pub(crate) fn with_modifiers(mut self, modifiers: Modifiers) -> ScrollDelta {
        self.modifiers = modifiers;
        self
    }

    /// The platform's scroll that this one is of, for a widget that hands
    /// it on to another program: a wheel's in notches, and a touchpad's in
    /// logical pixels.
    #[must_use]
    pub fn to_platform(&self) -> dukui_platform::PointerKind {
        use dukui_platform::ScrollPhase as Platform;
        let unit = if self.precise { 1.0 } else { super::notch() };
        dukui_platform::PointerKind::Scroll {
            x: self.delta.x / unit,
            y: self.delta.y / unit,
            precise: self.precise,
            phase: match self.phase {
                ScrollPhase::Begin => Platform::Begin,
                ScrollPhase::Update | ScrollPhase::Momentum => Platform::Update,
                ScrollPhase::End => Platform::End,
            },
        }
    }

    /// Where the pointer is, as [`PointerEvent::position`] says.
    #[must_use]
    pub fn position(&self) -> Point {
        self.position
    }

    /// How far, and which way.
    #[must_use]
    pub fn delta(&self) -> Vector {
        self.delta
    }

    /// Whether it came from a touchpad or a high-resolution wheel, rather
    /// than a wheel's notches.
    #[must_use]
    pub fn precise(&self) -> bool {
        self.precise
    }

    /// Where in the scroll it is.
    #[must_use]
    pub fn phase(&self) -> ScrollPhase {
        self.phase
    }

    /// When it happened, on the monotonic clock.
    #[must_use]
    pub fn time(&self) -> Duration {
        self.time
    }

    /// The modifiers held meanwhile: with Ctrl a wheel sizes rather than
    /// scrolls.
    #[must_use]
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    pub(crate) fn at(mut self, position: Point) -> ScrollDelta {
        self.position = position;
        self
    }

    /// The same scroll at `time`, for a test whose clock is another.
    #[cfg(feature = "testing")]
    pub(crate) fn stamped(self, time: Duration) -> ScrollDelta {
        ScrollDelta { time, ..self }
    }
}

/// Says what a drawing tablet's pad did.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum PadControl {
    /// A button went down or up.
    Button {
        /// Which button, counted from 0.
        number: u32,
        /// Whether it went down.
        pressed: bool,
    },
    /// A ring was touched.
    Ring {
        /// Which ring, counted from 0.
        number: u32,
        /// The angle in degrees from the top, clockwise; none when the
        /// finger lifted.
        angle: Option<f32>,
    },
    /// A strip was touched.
    Strip {
        /// Which strip, counted from 0.
        number: u32,
        /// The place along it, from 0 to 1; none when the finger lifted.
        position: Option<f32>,
    },
}

/// Holds an event of a drawing tablet's pad: a button, a ring or a strip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PadEvent {
    control: PadControl,
    time: Duration,
}

impl PadEvent {
    /// The event of `control` at `time`.
    pub(crate) fn new(control: PadControl, time: Duration) -> PadEvent {
        PadEvent { control, time }
    }

    /// What the pad did.
    #[must_use]
    pub fn control(&self) -> PadControl {
        self.control
    }

    /// When it happened, on the monotonic clock.
    #[must_use]
    pub fn time(&self) -> Duration {
        self.time
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dukui_platform::Modifiers;

    use super::{
        PadControl, PadEvent, PenGesture, PointerButton, PointerButtons, PointerEvent, PointerId,
        PointerKind, PointerPhase, PointerSample, ScrollDelta, ScrollPhase, Tilt, Tool,
    };
    use crate::layout::{Point, Size, Vector};

    fn mouse(phase: PointerPhase) -> PointerEvent {
        PointerEvent::builder(
            PointerKind::Mouse,
            phase,
            Point::new(4.0, 5.0),
            Duration::from_millis(3),
        )
    }

    #[test]
    fn an_event_and_its_samples_come_in_the_points_of_a_larger_element() {
        let went = |x, by| PointerSample::new(Point::new(x, 5.0), 3).moved(Vector::new(by, 0.0));
        let event = mouse(PointerPhase::Move)
            .with_movement(Vector::new(4.0, 0.0), Vector::new(4.0, 0.0))
            .with_samples(vec![went(2.0, 2.0), went(4.0, 2.0)], Vec::new())
            .placed(|at| Some(Point::new(at.x / 2.0 + 10.0, at.y / 2.0)));
        assert_eq!(event.position(), Point::new(12.0, 2.5));
        assert_eq!(event.movement(), Vector::new(2.0, 0.0));
        let along: Vec<f64> = event.coalesced().iter().map(|sample| sample.position().x).collect();
        assert_eq!(along, [11.0, 12.0]);
        assert_eq!(event.coalesced()[1].movement(), Vector::new(1.0, 0.0));
    }

    #[test]
    fn a_mouse_reports_nothing_a_pen_does() {
        let event = mouse(PointerPhase::Move);
        assert_eq!(event.pointer(), PointerId::MAIN);
        assert_eq!(event.kind(), PointerKind::Mouse);
        assert_eq!(event.position(), Point::new(4.0, 5.0));
        assert_eq!(event.time(), 3_000);
        assert_eq!(event.button(), None);
        assert!(event.buttons().iter().next().is_none());
        assert_eq!(event.pressure(), None);
        assert_eq!(event.tangential_pressure(), None);
        assert_eq!(event.tilt(), None);
        assert_eq!(event.twist(), None);
        assert_eq!(event.hover_distance(), None);
        assert_eq!(event.contact(), None);
        assert_eq!(event.tool(), None);
        assert_eq!(event.tool_id(), None);
        assert_eq!(event.pen_gesture(), None);
        assert!(event.coalesced().is_empty() && event.predicted().is_empty());
    }

    #[test]
    fn a_pen_reports_what_the_host_sets() {
        let tilt = Tilt { x: 12.0, y: -30.0 };
        let sample = PointerSample::new(Point::new(1.0, 2.0), 7_000)
            .pressure_of(0.5)
            .tilt_of(tilt)
            .moved(Vector::new(1.0, 0.0));
        let event = PointerEvent::builder(
            PointerKind::Pen,
            PointerPhase::Down,
            Point::new(1.0, 2.0),
            Duration::from_micros(7_500),
        )
        .of_pointer(PointerId::contact(3))
        .of_button(PointerButton::Primary, &[PointerButton::Primary, PointerButton::Barrel(1)])
        .with_modifiers(Modifiers { shift: true, ..Modifiers::default() })
        .with_pen(Some(0.5), Some(-0.25), Some(tilt), Some(90.0))
        .hovering_at(0.0)
        .with_tool(Tool::Eraser, Some(77))
        .with_movement(Vector::new(2.0, 1.0), Vector::new(3.0, 2.0))
        .with_samples(vec![sample], vec![sample.moved(Vector::new(2.0, 0.0))]);
        assert_eq!(event.pointer(), PointerId::contact(3));
        assert_eq!(event.button(), Some(PointerButton::Primary));
        assert!(event.buttons().contains(PointerButton::Barrel(1)));
        assert!(!event.buttons().contains(PointerButton::Secondary));
        assert!(event.modifiers().shift);
        assert_eq!(event.pressure(), Some(0.5));
        assert_eq!(event.tangential_pressure(), Some(-0.25));
        assert_eq!(event.tilt(), Some(tilt));
        assert_eq!(event.twist(), Some(90.0));
        assert_eq!(event.hover_distance(), Some(0.0));
        assert_eq!((event.tool(), event.tool_id()), (Some(Tool::Eraser), Some(77)));
        assert_eq!(event.time(), 7_500);
        assert_eq!(event.movement(), Vector::new(2.0, 1.0));
        assert_eq!(event.raw_movement(), Vector::new(3.0, 2.0));
        assert_eq!(event.coalesced(), [sample]);
        assert_eq!(event.predicted()[0].movement(), Vector::new(2.0, 0.0));
        assert_eq!(event.coalesced()[0].pressure(), Some(0.5));
        assert_eq!(event.coalesced()[0].tilt(), Some(tilt));
        assert_eq!(event.coalesced()[0].time(), 7_000);
    }

    #[test]
    fn a_touch_has_a_contact_and_a_pen_a_gesture() {
        let touch = mouse(PointerPhase::Down).with_contact(Size::new(6.0, 8.0));
        assert_eq!(touch.contact(), Some(Size::new(6.0, 8.0)));
        let squeeze = mouse(PointerPhase::PenGesture).of_gesture(PenGesture::Squeeze);
        assert_eq!(squeeze.pen_gesture(), Some(PenGesture::Squeeze));
    }

    #[test]
    fn a_held_button_is_listed_once() {
        let held = PointerButtons::of(&[PointerButton::Middle, PointerButton::Middle]);
        assert_eq!(held.iter().collect::<Vec<_>>(), [PointerButton::Middle]);
    }

    #[test]
    fn the_platforms_buttons_map_to_the_pointers() {
        use dukui_platform::Button;
        assert_eq!(PointerButton::from(Button::Primary), PointerButton::Primary);
        assert_eq!(PointerButton::from(Button::Forward), PointerButton::Forward);
        assert_eq!(PointerButton::from(Button::Other(0x118)), PointerButton::Other(0x118));
    }

    #[test]
    fn an_event_moved_to_a_widget_keeps_all_else() {
        let event = mouse(PointerPhase::Down).at(Point::new(1.0, 1.0));
        assert_eq!(event.position(), Point::new(1.0, 1.0));
        assert_eq!(event.phase(), PointerPhase::Down);
        assert_eq!(event.time(), 3_000);
    }

    #[test]
    fn the_samples_of_an_event_are_where_the_widget_has_it() {
        let sample = |x, y| PointerSample::new(Point::new(x, y), 3_000);
        let event = PointerEvent::builder(
            PointerKind::Mouse,
            PointerPhase::Move,
            Point::new(50.0, 40.0),
            Duration::from_micros(3_000),
        );
        let event = event
            .with_samples(vec![sample(48.0, 41.0), sample(50.0, 40.0)], vec![sample(53.0, 38.0)]);
        let event = event.at(Point::new(10.0, 5.0));
        assert_eq!(event.coalesced(), [sample(8.0, 6.0), sample(10.0, 5.0)]);
        assert_eq!(event.predicted(), [sample(13.0, 3.0)]);
    }

    #[test]
    fn a_scroll_says_how_far_how_finely_and_where_in_its_life() {
        let scroll = ScrollDelta::new(
            Point::new(1.0, 2.0),
            Vector::new(0.0, 9.0),
            true,
            ScrollPhase::Momentum,
            Duration::from_millis(5),
        )
        .at(Point::new(3.0, 4.0));
        assert_eq!(scroll.position(), Point::new(3.0, 4.0));
        assert_eq!(scroll.delta(), Vector::new(0.0, 9.0));
        assert!(scroll.precise());
        assert_eq!(scroll.phase(), ScrollPhase::Momentum);
        assert_eq!(scroll.time(), Duration::from_millis(5));
    }

    #[test]
    fn a_pad_event_names_its_control() {
        let ring = PadControl::Ring { number: 0, angle: Some(90.0) };
        let event = PadEvent::new(ring, Duration::from_millis(2));
        assert_eq!(event.control(), ring);
        assert_eq!(event.time(), Duration::from_millis(2));
    }
}
