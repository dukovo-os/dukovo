// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The events a widget gets (section 22.3 of the design): the platform's
//! pointer and key events in logical pixels, a wheel or touchpad scroll,
//! and the screen reader's actions.
//!
//! The platform gives points from the window's corner; DukUI's logical
//! pixels are those points divided by the person's text size (section
//! 11.1), so [`Event::from_platform`] divides. A pointer event's position
//! is then made the widget's own: measured from its top-left corner as the
//! layout placed it, before its transforms, whatever its reading direction.

use std::time::Duration;

use dukui_platform::{Button, Key, Modifiers, PointerKind};

use crate::access::Action;
use crate::layout::{Point, Vector};

/// Something that happened to a widget.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Event {
    /// A mouse, touch or pen event over it.
    Pointer(PointerEvent),
    /// A wheel or a touchpad scrolled over it.
    Scroll(ScrollDelta),
    /// A key went down, repeated or went up while it had the focus.
    Key(KeyEvent),
    /// The screen reader asked it to act.
    Action(Action),
}

/// What a pointer did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerPhase {
    /// It came onto the window.
    Enter,
    /// It left the window.
    Leave,
    /// It moved.
    Move,
    /// A button went down.
    Down,
    /// A button went up.
    Up,
}

/// A pointer's event, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointerEvent {
    position: Point,
    phase: PointerPhase,
    button: Option<Button>,
    modifiers: Modifiers,
    time: Duration,
}

impl PointerEvent {
    /// Where the pointer is: in the window as the window gets it, and in a
    /// widget from its top-left corner as the layout placed it.
    #[must_use]
    pub fn position(&self) -> Point {
        self.position
    }

    /// What it did.
    #[must_use]
    pub fn phase(&self) -> PointerPhase {
        self.phase
    }

    /// The button that went down or up, for [`PointerPhase::Down`] and
    /// [`PointerPhase::Up`].
    #[must_use]
    pub fn button(&self) -> Option<Button> {
        self.button
    }

    /// The modifiers held.
    #[must_use]
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// When it happened, on the monotonic clock.
    #[must_use]
    pub fn time(&self) -> Duration {
        self.time
    }

    /// The same event with the pointer at `position`.
    pub(crate) fn at(mut self, position: Point) -> PointerEvent {
        self.position = position;
        self
    }
}

/// A scroll by a wheel or a touchpad, in logical pixels: right and down are
/// positive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollDelta {
    position: Point,
    delta: Vector,
    steps: bool,
    time: Duration,
}

impl ScrollDelta {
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

    /// Whether it came in a wheel's steps; a touchpad scrolls smoothly.
    #[must_use]
    pub fn steps(&self) -> bool {
        self.steps
    }

    /// When it happened, on the monotonic clock.
    #[must_use]
    pub fn time(&self) -> Duration {
        self.time
    }

    pub(crate) fn at(mut self, position: Point) -> ScrollDelta {
        self.position = position;
        self
    }
}

/// A key event, as the platform gives it, for the widget with the focus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    /// What the key means, as the person's layout has it.
    pub key: Key,
    /// Where it is on the keyboard: its code (radix-input(2)), whatever the
    /// layout.
    pub code: u32,
    /// The text it types, if it types any.
    pub text: Option<String>,
    /// Whether it went down or repeated; otherwise it went up.
    pub pressed: bool,
    /// Whether this is a repeat of a key held down.
    pub repeat: bool,
    /// The modifiers held.
    pub modifiers: Modifiers,
    /// When it went, on the monotonic clock.
    pub time: Duration,
}

impl Event {
    /// The platform's pointer event in logical pixels at text size
    /// `text_size` (1 for 100 percent).
    pub(crate) fn from_platform(event: &dukui_platform::PointerEvent, text_size: f64) -> Event {
        let position = Point::new(event.x / text_size, event.y / text_size);
        let (phase, button) = match event.kind {
            PointerKind::Enter => (PointerPhase::Enter, None),
            PointerKind::Leave => (PointerPhase::Leave, None),
            PointerKind::Move => (PointerPhase::Move, None),
            PointerKind::Button { button, pressed: true } => (PointerPhase::Down, Some(button)),
            PointerKind::Button { button, pressed: false } => (PointerPhase::Up, Some(button)),
            PointerKind::Scroll { x, y, steps } => {
                let delta = Vector::new(x / text_size, y / text_size);
                return Event::Scroll(ScrollDelta { position, delta, steps, time: event.time });
            }
        };
        Event::Pointer(PointerEvent {
            position,
            phase,
            button,
            modifiers: event.modifiers,
            time: event.time,
        })
    }

    /// The platform's key event.
    pub(crate) fn from_platform_key(event: &dukui_platform::KeyEvent) -> Event {
        Event::Key(KeyEvent {
            key: event.key.clone(),
            code: event.code,
            text: event.text.clone(),
            pressed: event.pressed,
            repeat: event.repeat,
            modifiers: event.modifiers,
            time: event.time,
        })
    }

    /// Where a pointer or a scroll happened, which hit-testing follows.
    pub(crate) fn position(&self) -> Option<Point> {
        match self {
            Event::Pointer(pointer) => Some(pointer.position),
            Event::Scroll(scroll) => Some(scroll.position),
            Event::Key(_) | Event::Action(_) => None,
        }
    }

    /// The event that tells a widget the pointer has gone from it.
    pub(crate) fn left() -> Event {
        Event::Pointer(PointerEvent {
            position: Point::new(0.0, 0.0),
            phase: PointerPhase::Leave,
            button: None,
            modifiers: Modifiers::default(),
            time: Duration::ZERO,
        })
    }

    /// Whether the pointer left the window.
    pub(crate) fn is_leave(&self) -> bool {
        matches!(self, Event::Pointer(pointer) if pointer.phase == PointerPhase::Leave)
    }

    /// The same event with its position made `position`.
    pub(crate) fn at(&self, position: Point) -> Event {
        match self {
            Event::Pointer(pointer) => Event::Pointer(pointer.at(position)),
            Event::Scroll(scroll) => Event::Scroll(scroll.at(position)),
            Event::Key(_) | Event::Action(_) => self.clone(),
        }
    }
}

/// A pointer event at `position`, for the tests of hit-testing and events.
#[cfg(test)]
pub(crate) fn pointer(phase: PointerPhase, position: Point) -> Event {
    let button = matches!(phase, PointerPhase::Down | PointerPhase::Up).then_some(Button::Primary);
    Event::Pointer(PointerEvent {
        position,
        phase,
        button,
        modifiers: Modifiers::default(),
        time: Duration::ZERO,
    })
}

/// A scroll at `position` by `delta`, in steps of a wheel when `steps`,
/// for the tests.
#[cfg(test)]
pub(crate) fn wheel(position: Point, delta: Vector, steps: bool) -> Event {
    Event::Scroll(ScrollDelta { position, delta, steps, time: Duration::ZERO })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dukui_platform::{Button, Key, Modifiers, PointerKind, WindowId};

    use super::{Event, PointerPhase};
    use crate::layout::{Point, Vector};

    fn platform(kind: PointerKind) -> dukui_platform::PointerEvent {
        dukui_platform::PointerEvent {
            window: WindowId(1),
            kind,
            x: 300.0,
            y: 150.0,
            modifiers: Modifiers::default(),
            time: Duration::from_millis(4),
        }
    }

    #[test]
    fn points_become_logical_pixels_at_the_text_size() {
        let down = platform(PointerKind::Button { button: Button::Primary, pressed: true });
        let Event::Pointer(pointer) = Event::from_platform(&down, 1.5) else {
            panic!("a button is a pointer event");
        };
        assert_eq!(pointer.position(), Point::new(200.0, 100.0));
        assert_eq!(pointer.phase(), PointerPhase::Down);
        assert_eq!(pointer.button(), Some(Button::Primary));
    }

    #[test]
    fn a_wheel_is_a_scroll_in_logical_pixels() {
        let wheel = platform(PointerKind::Scroll { x: 0.0, y: 30.0, steps: true });
        let Event::Scroll(scroll) = Event::from_platform(&wheel, 2.0) else {
            panic!("a wheel is a scroll");
        };
        assert_eq!((scroll.delta(), scroll.steps()), (Vector::new(0.0, 15.0), true));
        assert_eq!(scroll.position(), Point::new(150.0, 75.0));
    }

    #[test]
    fn a_key_keeps_what_the_platform_says_and_has_no_position() {
        let key = dukui_platform::KeyEvent {
            window: WindowId(1),
            key: Key::Character("a".to_owned()),
            code: 30,
            text: Some("a".to_owned()),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            time: Duration::from_millis(4),
        };
        let event = Event::from_platform_key(&key);
        assert_eq!(event.position(), None);
        let Event::Key(key) = event else { panic!("a key is a key event") };
        assert_eq!(
            (key.key, key.code, key.text.as_deref()),
            (Key::Character("a".to_owned()), 30, Some("a"))
        );
    }
}
