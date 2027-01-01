// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer: where it is over which window, its buttons, and its
//! scrolling, and the shape it shows.
//!
//! A scroll comes as several events, one for each axis and one for the
//! steps of a wheel, which `wl_pointer.frame` ends: they are told as one
//! [`PointerKind::Scroll`] when the frame ends. The window server has
//! `wl_pointer.frame` and `axis_source` from version 5 of `wl_pointer`,
//! `axis_value120` from version 8, which the seat is bound in.
//!
//! The axis source says what scrolled. A wheel's clicks are told in
//! notches, from `axis_value120` (`axis_discrete` below version 8), so a
//! client scrolls it by lines. Fingers on a touchpad are told as a
//! gesture: it begins with the first frame, goes on with each frame, and
//! ends with the `axis_stop` that comes when the fingers lift, which is
//! what starts a coast. A source that has no lift is told as one update
//! and its end at once.
//!
//! An event that carries no time of its own, as the pointer entering or
//! leaving a window, is told with the time of the last that had one, and
//! with zero before any came.
//!
//! The shape is set again each time the pointer enters a window: the
//! window server forgets it on leave. `wp_cursor_shape_v1` has no
//! shape that hides the pointer, so that one is `wl_pointer.set_cursor`
//! with no surface.

use std::time::Duration;

use wayland_client::protocol::wl_pointer;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1;
use wayland_protocols::wp::cursor_shape::v1::client::wp_cursor_shape_device_v1::Shape;
use wayland_protocols::wp::input_timestamps::zv1::client::zwp_input_timestamps_v1;

use super::Told;
use super::primary::Input;
use crate::{Button, CursorShape, Event, PointerEvent, PointerKind, ScrollPhase, WindowId};

/// The codes of a pointer's buttons, as the input layer numbers them
/// (radix-input(2)).
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;
const BTN_SIDE: u32 = 0x113;
const BTN_EXTRA: u32 = 0x114;
const BTN_FORWARD: u32 = 0x115;
const BTN_BACK: u32 = 0x116;

/// The button a code is.
pub(super) fn button_of(code: u32) -> Button {
    match code {
        BTN_LEFT => Button::Primary,
        BTN_RIGHT => Button::Secondary,
        BTN_MIDDLE => Button::Middle,
        BTN_SIDE | BTN_BACK => Button::Back,
        BTN_EXTRA | BTN_FORWARD => Button::Forward,
        other => Button::Other(other),
    }
}

/// The shape of `wp_cursor_shape_v1` that shows as `shape`, or none for
/// the shape that hides the pointer.
fn shape_of(shape: CursorShape) -> Option<Shape> {
    Some(match shape {
        CursorShape::Default => Shape::Default,
        CursorShape::Pointer => Shape::Pointer,
        CursorShape::Text => Shape::Text,
        CursorShape::Progress => Shape::Progress,
        CursorShape::Wait => Shape::Wait,
        CursorShape::NotAllowed => Shape::NotAllowed,
        CursorShape::Grab => Shape::Grab,
        CursorShape::Grabbing => Shape::Grabbing,
        CursorShape::Copy => Shape::Copy,
        CursorShape::Move => Shape::Move,
        CursorShape::Link => Shape::Alias,
        CursorShape::ColumnResize => Shape::ColResize,
        CursorShape::RowResize => Shape::RowResize,
        CursorShape::Crosshair => Shape::Crosshair,
        CursorShape::Hidden => return None,
    })
}

/// What scrolled, as `wl_pointer.axis_source` says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Source {
    /// A source that has no lift and no notches, such as a pointing
    /// stick's scrolling, or none named.
    #[default]
    Continuous,
    /// A wheel's clicks, or its tilts to the side, which click as its
    /// turns do.
    Wheel,
    /// Fingers on a touchpad.
    Finger,
}

impl Source {
    fn of(source: wl_pointer::AxisSource) -> Source {
        match source {
            wl_pointer::AxisSource::Wheel | wl_pointer::AxisSource::WheelTilt => Source::Wheel,
            wl_pointer::AxisSource::Finger => Source::Finger,
            _ => Source::Continuous,
        }
    }
}

/// How many `axis_value120` units a wheel's notch is.
const NOTCH: f64 = 120.0;

/// A scroll as far as `wl_pointer.frame` has not ended it, and whether
/// fingers are on the touchpad from an earlier frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Scroll {
    x: f64,
    y: f64,
    /// The wheel's notches, when it said them.
    notches: Option<(f64, f64)>,
    source: Source,
    /// The fingers lifted.
    stopped: bool,
    /// An axis event came.
    any: bool,
    /// Fingers scroll from an earlier frame, so the next frame goes on
    /// their gesture.
    fingers: bool,
}

impl Scroll {
    /// An axis moved by `value` points: down and right are positive.
    fn axis(&mut self, axis: wl_pointer::Axis, value: f64) {
        match axis {
            wl_pointer::Axis::HorizontalScroll => self.x += value,
            _ => self.y += value,
        }
        self.any = true;
    }

    /// A wheel turned `notches`, a notch being one click, along `axis`.
    fn steps(&mut self, axis: wl_pointer::Axis, notches: f64) {
        let (x, y) = self.notches.unwrap_or_default();
        self.notches = Some(match axis {
            wl_pointer::Axis::HorizontalScroll => (x + notches, y),
            _ => (x, y + notches),
        });
        self.any = true;
    }

    /// What the frame's events came to, if any came: the scroll events to
    /// tell, in order. The gesture of fingers carries over to the next
    /// frame.
    fn end(&mut self) -> Vec<PointerKind> {
        let fingers = self.fingers;
        let frame = std::mem::replace(self, Scroll { fingers, ..Scroll::default() });
        if !frame.any && !frame.stopped {
            return Vec::new();
        }
        let scroll = |x, y, precise, phase| PointerKind::Scroll { x, y, precise, phase };
        if frame.source == Source::Finger || fingers {
            let phase = match (frame.stopped, fingers) {
                (true, _) => ScrollPhase::End,
                (false, true) => ScrollPhase::Update,
                (false, false) => ScrollPhase::Begin,
            };
            self.fingers = !frame.stopped;
            return vec![scroll(frame.x, frame.y, true, phase)];
        }
        match frame.notches {
            Some((x, y)) if frame.source == Source::Wheel => {
                vec![scroll(x, y, false, ScrollPhase::Update)]
            }
            _ => vec![
                scroll(frame.x, frame.y, true, ScrollPhase::Update),
                scroll(0.0, 0.0, true, ScrollPhase::End),
            ],
        }
    }
}

/// The pointer.
#[derive(Debug, Default)]
pub(super) struct Pointer {
    /// The window it is over.
    pub(super) over: Option<WindowId>,
    /// The serial of the last time it entered a window, which sets its
    /// shape.
    serial: u32,
    at: (f64, f64),
    /// The time of the last event that had one, for those that have
    /// none.
    last: Duration,
    /// The time of the event that comes next, from the window server's
    /// input timestamps.
    pub(super) time: Option<Duration>,
    scroll: Scroll,
    /// The time of the last axis event of the frame in progress: the one
    /// the frame's scroll event carries.
    scrolled: Duration,
    /// The object the seat made, and what sets its shape, while the
    /// seat has a pointer.
    pub(super) object: Option<wl_pointer::WlPointer>,
    pub(super) device: Option<wp_cursor_shape_device_v1::WpCursorShapeDeviceV1>,
    /// What tells the times of its events, if the window server does.
    pub(super) times: Option<zwp_input_timestamps_v1::ZwpInputTimestampsV1>,
}

impl Pointer {
    /// The time of an event that carries `milliseconds`: the one the
    /// input timestamps told, if one came.
    fn time_of(&mut self, milliseconds: u32) -> Duration {
        let time = self.time.take().unwrap_or(Duration::from_millis(milliseconds.into()));
        self.last = time;
        time
    }
}

impl Told {
    /// The event of the pointer over the window it is over.
    fn pointed(&self, kind: PointerKind, time: Duration) -> Option<Event> {
        let window = self.pointer.over?;
        let (x, y) = self.pointer.at;
        let modifiers = self.keyboard.held_modifiers();
        Some(Event::Pointer(PointerEvent { window, kind, x, y, modifiers, time }))
    }

    /// Has the pointer show the shape of the window it is over.
    pub(super) fn show_cursor(&self) {
        let Some(window) = self.pointer.over.and_then(|over| self.windows.get(&over)) else {
            return;
        };
        let serial = self.pointer.serial;
        match (shape_of(window.cursor), &self.pointer.device, &self.pointer.object) {
            (Some(shape), Some(device), _) => device.set_shape(serial, shape),
            (None, _, Some(pointer)) => pointer.set_cursor(serial, None, 0, 0),
            _ => {}
        }
    }
}

impl Dispatch<wl_pointer::WlPointer, ()> for Told {
    fn event(
        told: &mut Told,
        _pointer: &wl_pointer::WlPointer,
        event: wl_pointer::Event,
        (): &(),
        _connection: &Connection,
        _handle: &QueueHandle<Told>,
    ) {
        let (kind, time) = match event {
            wl_pointer::Event::Enter { serial, surface, surface_x, surface_y } => {
                told.pointer.serial = serial;
                told.pointer.over = surface.data::<WindowId>().copied();
                told.pointer.at = told.within(told.pointer.over, (surface_x, surface_y));
                told.show_cursor();
                (PointerKind::Enter, told.pointer.last)
            }
            wl_pointer::Event::Leave { .. } => {
                told.primary.pointer_left();
                let event = told.pointed(PointerKind::Leave, told.pointer.last);
                told.pointer.over = None;
                told.events.extend(event);
                return;
            }
            wl_pointer::Event::Motion { time, surface_x, surface_y } => {
                told.pointer.at = told.within(told.pointer.over, (surface_x, surface_y));
                (PointerKind::Move, told.pointer.time_of(time))
            }
            wl_pointer::Event::Button { serial, time, button, state } => {
                let pressed = state == WEnum::Value(wl_pointer::ButtonState::Pressed);
                told.note_input(serial, Input::Button(button), pressed);
                let kind = PointerKind::Button { button: button_of(button), pressed };
                (kind, told.pointer.time_of(time))
            }
            wl_pointer::Event::Axis { time, axis: WEnum::Value(axis), value } => {
                told.pointer.scrolled = told.pointer.time_of(time);
                told.pointer.scroll.axis(axis, value);
                return;
            }
            wl_pointer::Event::AxisSource { axis_source: WEnum::Value(source) } => {
                told.pointer.scroll.source = Source::of(source);
                return;
            }
            wl_pointer::Event::AxisStop { time, .. } => {
                told.pointer.scrolled = told.pointer.time_of(time);
                told.pointer.scroll.stopped = true;
                return;
            }
            wl_pointer::Event::AxisValue120 { axis: WEnum::Value(axis), value120 } => {
                told.pointer.scroll.steps(axis, f64::from(value120) / NOTCH);
                return;
            }
            // A window server below version 8 says a wheel's notches whole.
            wl_pointer::Event::AxisDiscrete { axis: WEnum::Value(axis), discrete } => {
                told.pointer.scroll.steps(axis, f64::from(discrete));
                return;
            }
            wl_pointer::Event::Frame => {
                let time = told.pointer.scrolled;
                for kind in told.pointer.scroll.end() {
                    told.events.extend(told.pointed(kind, time));
                }
                return;
            }
            _ => return,
        };
        told.events.extend(told.pointed(kind, time));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_a_button() {
        assert_eq!(button_of(0x110), Button::Primary);
        assert_eq!(button_of(0x111), Button::Secondary);
        assert_eq!(button_of(0x112), Button::Middle);
        assert_eq!(button_of(0x113), Button::Back);
        assert_eq!(button_of(0x116), Button::Back);
        assert_eq!(button_of(0x114), Button::Forward);
        assert_eq!(button_of(0x115), Button::Forward);
        assert_eq!(button_of(0x117), Button::Other(0x117));
    }

    /// A frame of `source` that moved the axes by `x` and `y` points.
    fn frame(scroll: &mut Scroll, source: Source, x: f64, y: f64) -> Vec<PointerKind> {
        scroll.source = source;
        scroll.axis(wl_pointer::Axis::HorizontalScroll, x);
        scroll.axis(wl_pointer::Axis::VerticalScroll, y);
        scroll.end()
    }

    fn fingers(x: f64, y: f64, phase: ScrollPhase) -> PointerKind {
        PointerKind::Scroll { x, y, precise: true, phase }
    }

    #[test]
    fn a_frame_with_no_axis_event_tells_nothing() {
        assert_eq!(Scroll::default().end(), []);
    }

    #[test]
    fn the_axis_events_of_a_frame_are_one_scroll_and_the_next_frame_starts_from_nothing() {
        let mut scroll = Scroll { source: Source::Finger, ..Scroll::default() };
        scroll.axis(wl_pointer::Axis::VerticalScroll, 7.5);
        scroll.axis(wl_pointer::Axis::VerticalScroll, 7.5);
        scroll.axis(wl_pointer::Axis::HorizontalScroll, -2.0);
        assert_eq!(scroll.end(), [fingers(-2.0, 15.0, ScrollPhase::Begin)]);
        assert_eq!(scroll.end(), []);
        assert_eq!(
            frame(&mut scroll, Source::Finger, 0.0, 1.0),
            [fingers(0.0, 1.0, ScrollPhase::Update)]
        );
    }

    #[test]
    fn fingers_begin_on_their_first_frame_go_on_and_end_at_the_stop() {
        let mut scroll = Scroll::default();
        let told = [
            frame(&mut scroll, Source::Finger, 0.0, 4.0),
            frame(&mut scroll, Source::Finger, 0.0, 6.0),
            frame(&mut scroll, Source::Finger, 0.0, 5.0),
        ];
        let phases = [ScrollPhase::Begin, ScrollPhase::Update, ScrollPhase::Update];
        for (told, (phase, y)) in told.iter().zip(phases.into_iter().zip([4.0, 6.0, 5.0])) {
            assert_eq!(told, &[fingers(0.0, y, phase)]);
        }
        scroll.source = Source::Finger;
        scroll.stopped = true;
        assert_eq!(scroll.end(), [fingers(0.0, 0.0, ScrollPhase::End)]);
        // The next touch is a new gesture.
        assert_eq!(
            frame(&mut scroll, Source::Finger, 0.0, 3.0),
            [fingers(0.0, 3.0, ScrollPhase::Begin)]
        );
    }

    #[test]
    fn a_stop_ends_the_fingers_whichever_source_the_frame_names() {
        let mut scroll = Scroll::default();
        frame(&mut scroll, Source::Finger, 0.0, 4.0);
        scroll.stopped = true;
        assert_eq!(scroll.end(), [fingers(0.0, 0.0, ScrollPhase::End)]);
        assert!(!scroll.fingers);
    }

    #[test]
    fn a_wheel_is_told_in_notches_whatever_points_the_window_server_adds() {
        let mut scroll = Scroll { source: Source::Wheel, ..Scroll::default() };
        scroll.axis(wl_pointer::Axis::VerticalScroll, 30.0);
        scroll.steps(wl_pointer::Axis::VerticalScroll, 120.0 / NOTCH);
        scroll.steps(wl_pointer::Axis::VerticalScroll, 60.0 / NOTCH);
        scroll.steps(wl_pointer::Axis::HorizontalScroll, -1.0);
        assert_eq!(
            scroll.end(),
            [PointerKind::Scroll { x: -1.0, y: 1.5, precise: false, phase: ScrollPhase::Update }]
        );
    }

    #[test]
    fn a_wheel_without_notches_scrolls_smoothly_and_ends_at_once() {
        let mut scroll = Scroll::default();
        assert_eq!(
            frame(&mut scroll, Source::Wheel, 0.0, 15.0),
            [fingers(0.0, 15.0, ScrollPhase::Update), fingers(0.0, 0.0, ScrollPhase::End)]
        );
    }

    #[test]
    fn a_source_with_no_lift_is_one_update_and_its_end() {
        let mut scroll = Scroll::default();
        assert_eq!(
            frame(&mut scroll, Source::Continuous, 2.0, 3.0),
            [fingers(2.0, 3.0, ScrollPhase::Update), fingers(0.0, 0.0, ScrollPhase::End)]
        );
        assert!(!scroll.fingers, "it starts no gesture of fingers");
    }

    #[test]
    fn the_sources_the_window_server_names_are_ours() {
        assert_eq!(Source::of(wl_pointer::AxisSource::Wheel), Source::Wheel);
        assert_eq!(Source::of(wl_pointer::AxisSource::Finger), Source::Finger);
        assert_eq!(Source::of(wl_pointer::AxisSource::Continuous), Source::Continuous);
        assert_eq!(Source::of(wl_pointer::AxisSource::WheelTilt), Source::Wheel);
    }

    #[test]
    fn a_wheel_s_tilt_is_told_in_notches_as_its_turns_are() {
        let mut scroll =
            Scroll { source: Source::of(wl_pointer::AxisSource::WheelTilt), ..Scroll::default() };
        scroll.axis(wl_pointer::Axis::HorizontalScroll, 15.0);
        scroll.steps(wl_pointer::Axis::HorizontalScroll, 1.0);
        assert_eq!(
            scroll.end(),
            [PointerKind::Scroll { x: 1.0, y: 0.0, precise: false, phase: ScrollPhase::Update }]
        );
    }

    #[test]
    fn a_time_the_timestamps_told_wins_over_the_milliseconds_and_is_used_once() {
        let mut pointer = Pointer::default();
        assert_eq!(pointer.time_of(1500), Duration::from_millis(1500));
        pointer.time = Some(Duration::new(3, 123_456_789));
        assert_eq!(pointer.time_of(1500), Duration::new(3, 123_456_789));
        assert_eq!(pointer.last, Duration::new(3, 123_456_789));
        assert_eq!(pointer.time_of(2000), Duration::from_millis(2000));
    }

    #[test]
    fn every_shape_but_the_hidden_one_is_a_shape_of_the_window_server() {
        assert_eq!(shape_of(CursorShape::ColumnResize), Some(Shape::ColResize));
        assert_eq!(shape_of(CursorShape::Text), Some(Shape::Text));
        assert_eq!(shape_of(CursorShape::Hidden), None);
    }
}
