// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The pointer: where it is over which window, its buttons, and its
//! scrolling, and the shape it shows.
//!
//! A scroll comes as several events, one for each axis and one for the
//! steps of a wheel, which `wl_pointer.frame` ends: they are told as one
//! [`PointerKind::Scroll`] when the frame ends. The window server has
//! `wl_pointer.frame` from version 5 of `wl_pointer`, which the seat is
//! bound in.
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
use crate::{Button, CursorShape, Event, PointerEvent, PointerKind, WindowId};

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
        CursorShape::ColumnResize => Shape::ColResize,
        CursorShape::RowResize => Shape::RowResize,
        CursorShape::Crosshair => Shape::Crosshair,
        CursorShape::Hidden => return None,
    })
}

/// A scroll as far as `wl_pointer.frame` has not ended it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Scroll {
    x: f64,
    y: f64,
    /// A wheel's steps came with it.
    steps: bool,
    /// An axis event came.
    any: bool,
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

    /// What the frame's events came to, if any came.
    fn end(&mut self) -> Option<PointerKind> {
        let scroll = std::mem::take(self);
        scroll.any.then_some(PointerKind::Scroll { x: scroll.x, y: scroll.y, steps: scroll.steps })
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
                told.pointer.at = (surface_x, surface_y);
                told.pointer.serial = serial;
                told.pointer.over = surface.data::<WindowId>().copied();
                told.show_cursor();
                (PointerKind::Enter, told.pointer.last)
            }
            wl_pointer::Event::Leave { .. } => {
                let event = told.pointed(PointerKind::Leave, told.pointer.last);
                told.pointer.over = None;
                told.events.extend(event);
                return;
            }
            wl_pointer::Event::Motion { time, surface_x, surface_y } => {
                told.pointer.at = (surface_x, surface_y);
                (PointerKind::Move, told.pointer.time_of(time))
            }
            wl_pointer::Event::Button { serial, time, button, state } => {
                let pressed = state == WEnum::Value(wl_pointer::ButtonState::Pressed);
                if pressed {
                    told.note_input(serial);
                }
                let kind = PointerKind::Button { button: button_of(button), pressed };
                (kind, told.pointer.time_of(time))
            }
            wl_pointer::Event::Axis { time, axis: WEnum::Value(axis), value } => {
                told.pointer.scrolled = told.pointer.time_of(time);
                told.pointer.scroll.axis(axis, value);
                return;
            }
            wl_pointer::Event::AxisStop { time, .. } => {
                told.pointer.time_of(time);
                return;
            }
            wl_pointer::Event::AxisValue120 { .. } | wl_pointer::Event::AxisDiscrete { .. } => {
                told.pointer.scroll.steps = true;
                return;
            }
            wl_pointer::Event::Frame => {
                let Some(kind) = told.pointer.scroll.end() else { return };
                (kind, told.pointer.scrolled)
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

    #[test]
    fn the_axis_events_of_a_frame_are_one_scroll() {
        let mut scroll = Scroll::default();
        assert_eq!(scroll.end(), None);
        scroll.axis(wl_pointer::Axis::VerticalScroll, 7.5);
        scroll.axis(wl_pointer::Axis::VerticalScroll, 7.5);
        scroll.axis(wl_pointer::Axis::HorizontalScroll, -2.0);
        scroll.steps = true;
        assert_eq!(scroll.end(), Some(PointerKind::Scroll { x: -2.0, y: 15.0, steps: true }));
        // The next frame starts from nothing.
        assert_eq!(scroll.end(), None);
        scroll.axis(wl_pointer::Axis::VerticalScroll, 1.0);
        assert_eq!(scroll.end(), Some(PointerKind::Scroll { x: 0.0, y: 1.0, steps: false }));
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
