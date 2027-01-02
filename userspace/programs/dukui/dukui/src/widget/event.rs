// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The events a widget gets (section 22.3 of the design): the platform's
//! pointer and key events in logical pixels, a wheel or touchpad scroll,
//! the screen reader's actions, and what a text control is given: typed
//! text, an input method's composition, commit and deletion, a paste's
//! answer, and the edit commands a key, a menu or the palette reached on
//! it (section 14.6). The key and pointer types are in `key` and
//! `pointer`.
//!
//! The platform gives points from the window's corner; DukUI's logical
//! pixels are those points divided by the person's text size (section
//! 11.1), so [`Event::from_platform`] divides. A pointer event's position
//! is then made the widget's own: measured from its top-left corner as the
//! layout placed it, before its transforms, whatever its reading direction.

pub(crate) mod key;
mod pointer;

use std::time::Duration;

pub use key::{KeyCode, KeyEvent, KeyPhase, KeySet};
pub use pointer::{
    PadControl, PadEvent, PenGesture, PointerButton, PointerButtons, PointerEvent, PointerId,
    PointerKind, PointerPhase, PointerSample, ScrollDelta, ScrollPhase, Tilt, Tool,
};

pub use dukui_text::edit::Composition;

use crate::access::Action;
use crate::controls::own::OwnCommand;
use crate::game::PointerLock;
use crate::layout::{Point, Vector};
use crate::standard::Standard;
use crate::widget::Edge;

/// How many lines of body text a wheel's notch scrolls.
const LINES_PER_NOTCH: f64 = 3.0;

/// How far a wheel's notch scrolls, in logical pixels: whole lines of body
/// text, so the wheel moves by what the person reads.
pub(crate) fn notch() -> f64 {
    LINES_PER_NOTCH * f64::from(crate::TextStyle::body().line_height())
}

/// Something that happened to a widget.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
#[expect(
    clippy::large_enum_variant,
    reason = "a pointer's moves are most of the events, and a box would allocate for each"
)]
pub enum Event {
    /// A mouse, touch or pen event over it.
    Pointer(PointerEvent),
    /// A wheel or a touchpad scrolled over it.
    Scroll(ScrollDelta),
    /// A key went down, repeated or went up while it had the focus.
    Key(KeyEvent),
    /// The screen reader asked it to act.
    Action(Action),
    /// Text a key typed while it had the focus, which no widget took as a
    /// key: what a text control inserts.
    Text(String),
    /// Text the input method, a dead key, the emoji picker or the password
    /// manager committed, in place of the composition. It reaches a widget
    /// that tells the input method its text, which a custom widget cannot
    /// yet.
    #[doc(hidden)]
    Commit(String),
    /// The input method's composition so far, which a text control shows
    /// at its caret, underlined, and keeps out of its value; an empty one
    /// ends it, as when a dead key is canceled or the focus leaves.
    Compose(Composition),
    /// The input method deletes this many characters (Unicode scalar
    /// values) before the selection and after it.
    DeleteAround(usize, usize),
    /// The clipboard's text, answering the widget's own paste: the
    /// clipboard is read away from the UI thread, as the program that
    /// holds it may be slow. Only DukUI's own text controls paste.
    #[doc(hidden)]
    Pasted(String),
    /// An edit command (Cut, Copy, Paste, Select All and the rest) that a
    /// key, a menu or the palette reached on the focused widget, which
    /// offered it. Only DukUI's own widgets offer edit commands.
    #[doc(hidden)]
    Standard(Standard),
    /// The person did something in the list it shows over the window.
    /// Only DukUI's own widgets show one.
    #[doc(hidden)]
    Popup(PopupEvent),
    /// The app opens the context menu of the element at this point of it,
    /// where something was dropped.
    #[doc(hidden)]
    MenuAt(Point),
    /// The widget gained the keyboard's focus (`true`) or lost it
    /// (`false`), whether by a key, a click or the app's own view.
    Focus(bool),
    /// A drawing tablet's pad did something (a button, a ring or a strip),
    /// which goes to the focused widget alone, as the keyboard's events do
    /// (section 16.3).
    Pad(PadEvent),
    /// The window server holds the pointer for it, or doesn't, or does no
    /// more. Only a game's view asks for that.
    #[doc(hidden)]
    PointerLock(PointerLock),
    /// Something on the popup that it shows sent this command, which is of
    /// its own group. Only DukUI's own widgets show one.
    #[doc(hidden)]
    Own(OwnCommand),
    /// Something came for the widget that it asked for. Only a web page's
    /// view does.
    #[doc(hidden)]
    News,
}

/// What the person did in the list a widget shows over the window, as a
/// combo box shows its choices: the window sends it to the
/// widget, which owns the list's state. Rows are counted from the first
/// that shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(hidden)]
pub enum PopupEvent {
    /// The pointer is over a row.
    Hover(usize),
    /// A row was pressed.
    Pick(usize),
    /// The press was let go over a row, which ends a drag along them.
    Release(usize),
    /// The wheel moved the list by this many rows, a positive number
    /// toward its end.
    Scroll(isize),
    /// A menu of a menu bar asks the bar for the menu this many places
    /// along it, after it: Right in the last item column, as the arrow
    /// keys of a menu bar do.
    Step(isize),
    /// Alt was pressed with this letter: a menu bar opens the menu whose
    /// title has it as its access key.
    AccessKey(char),
    /// The list or the surface is to close: a press outside it and the
    /// widget, Escape over a surface, the window server's dismissal of a
    /// popup, or the person closing a dialog.
    Dismiss,
    /// The window server placed the popup on this side of what it is
    /// placed against, which differs from the side the popup asked for
    /// when the screen's edge flipped it. The popup's content is told,
    /// so a bubble's arrow points at its element from where it is.
    Placed(Edge),
    /// The middle of what the popup is placed against is this many logical
    /// pixels along the side that faces it, from the popup's left edge
    /// above or below it and from its top edge beside it. The window
    /// server slides a popup to keep it on the screen, so a bubble's arrow
    /// does not point from its own middle.
    Aimed(i32),
}

impl Event {
    /// The platform's pointer event in logical pixels at text size
    /// `text_size` (1 for 100 percent). The platform cannot yet tell a
    /// touchpad from a mouse, so every pointer is a mouse.
    pub(crate) fn from_platform(event: &dukui_platform::PointerEvent, text_size: f64) -> Event {
        use dukui_platform::PointerKind as Platform;

        let position = Point::new(event.x / text_size, event.y / text_size);
        let (phase, button) = match event.kind {
            Platform::Enter => (PointerPhase::Enter, None),
            Platform::Leave => (PointerPhase::Leave, None),
            Platform::Move => (PointerPhase::Move, None),
            Platform::Button { button, pressed: true } => (PointerPhase::Down, Some(button)),
            Platform::Button { button, pressed: false } => (PointerPhase::Up, Some(button)),
            Platform::Scroll { x, y, precise, phase } => {
                // A wheel turns only down, so Shift turns it sideways.
                let (x, y) =
                    if !precise && event.modifiers.shift && x == 0.0 { (y, 0.0) } else { (x, y) };
                let delta = if precise {
                    Vector::new(x / text_size, y / text_size)
                } else {
                    Vector::new(x * notch(), y * notch())
                };
                let scroll = ScrollDelta::new(position, delta, precise, phase.into(), event.time);
                return Event::Scroll(scroll.with_modifiers(event.modifiers));
            }
        };
        let pointer = PointerEvent::builder(PointerKind::Mouse, phase, position, event.time)
            .with_modifiers(event.modifiers);
        Event::Pointer(match (phase, button) {
            // The platform names no other buttons held, so a press holds
            // the one it names and a release holds none.
            (PointerPhase::Down, Some(button)) => {
                let button = PointerButton::from(button);
                pointer.of_button(button, &[button])
            }
            (_, Some(button)) => pointer.of_button(PointerButton::from(button), &[]),
            (_, None) => pointer,
        })
    }

    /// The platform's key event, with the keys held when it came.
    pub(crate) fn from_platform_key(event: &dukui_platform::KeyEvent, keys_down: KeySet) -> Event {
        Event::Key(KeyEvent::new(event, keys_down))
    }

    /// Where a pointer or a scroll happened, which hit-testing follows.
    pub(crate) fn position(&self) -> Option<Point> {
        match self {
            Event::Pointer(pointer) => Some(pointer.position()),
            Event::Scroll(scroll) => Some(scroll.position()),
            Event::MenuAt(at) => Some(*at),
            Event::Key(_)
            | Event::Action(_)
            | Event::Text(_)
            | Event::Commit(_)
            | Event::Compose(_)
            | Event::DeleteAround(..)
            | Event::Pasted(_)
            | Event::Standard(_)
            | Event::Popup(_)
            | Event::Pad(_)
            | Event::PointerLock(_)
            | Event::Own(_)
            | Event::News
            | Event::Focus(_) => None,
        }
    }

    /// The event that tells a widget the pointer has gone from it.
    pub(crate) fn left() -> Event {
        let origin = Point::new(0.0, 0.0);
        Event::Pointer(PointerEvent::builder(
            PointerKind::Mouse,
            PointerPhase::Leave,
            origin,
            Duration::ZERO,
        ))
    }

    /// Whether the pointer left the window.
    pub(crate) fn is_leave(&self) -> bool {
        matches!(self, Event::Pointer(pointer) if pointer.phase() == PointerPhase::Leave)
    }

    /// Whether the pointer came over what the event is for, moved there or
    /// was pressed there: what a widget that overhears is told of also when
    /// another one took it.
    pub(crate) fn is_overheard(&self) -> bool {
        let heard =
            |phase| matches!(phase, PointerPhase::Enter | PointerPhase::Move | PointerPhase::Down);
        matches!(self, Event::Pointer(pointer) if heard(pointer.phase()))
    }

    /// The same event with its position made `position`.
    pub(crate) fn at(&self, position: Point) -> Event {
        match self {
            Event::Pointer(pointer) => Event::Pointer(pointer.clone().at(position)),
            Event::Scroll(scroll) => Event::Scroll(scroll.at(position)),
            Event::MenuAt(_) => Event::MenuAt(position),
            Event::Key(_)
            | Event::Action(_)
            | Event::Text(_)
            | Event::Commit(_)
            | Event::Compose(_)
            | Event::DeleteAround(..)
            | Event::Pasted(_)
            | Event::Standard(_)
            | Event::Popup(_)
            | Event::Pad(_)
            | Event::PointerLock(_)
            | Event::Own(_)
            | Event::News
            | Event::Focus(_) => self.clone(),
        }
    }
}

/// A pointer event at `position`, for the tests of hit-testing and events.
#[cfg(test)]
pub(crate) fn pointer(phase: PointerPhase, position: Point) -> Event {
    let event = PointerEvent::builder(PointerKind::Mouse, phase, position, Duration::ZERO);
    Event::Pointer(match phase {
        PointerPhase::Down => event.of_button(PointerButton::Primary, &[PointerButton::Primary]),
        PointerPhase::Up => event.of_button(PointerButton::Primary, &[]),
        _ => event,
    })
}

/// A scroll at `position` by `delta`, in steps of a wheel when `steps`,
/// for the tests.
#[cfg(test)]
pub(crate) fn wheel(position: Point, delta: Vector, steps: bool) -> Event {
    Event::Scroll(ScrollDelta::new(position, delta, !steps, ScrollPhase::Update, Duration::ZERO))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use dukui_platform::{Button, Key, Modifiers, WindowId};

    use super::{
        Event, KeyCode, KeyPhase, KeySet, PointerButton, PointerKind, PointerPhase, ScrollPhase,
    };
    use crate::layout::{Point, Vector};

    fn platform(kind: dukui_platform::PointerKind) -> dukui_platform::PointerEvent {
        dukui_platform::PointerEvent {
            window: WindowId(1),
            kind,
            x: 300.0,
            y: 150.0,
            modifiers: Modifiers::default(),
            time: Duration::from_millis(4),
        }
    }

    fn pointer_of(event: Event) -> super::PointerEvent {
        let Event::Pointer(pointer) = event else { panic!("a button is a pointer event") };
        pointer
    }

    #[test]
    fn points_become_logical_pixels_at_the_text_size() {
        let down = platform(dukui_platform::PointerKind::Button {
            button: Button::Primary,
            pressed: true,
        });
        let pointer = pointer_of(Event::from_platform(&down, 1.5));
        assert_eq!(pointer.position(), Point::new(200.0, 100.0));
        assert_eq!(pointer.phase(), PointerPhase::Down);
        assert_eq!(pointer.button(), Some(PointerButton::Primary));
        assert_eq!(pointer.time(), 4_000);
    }

    #[test]
    fn the_platforms_pointer_is_a_mouse_that_holds_the_button_it_pressed() {
        let kind = |pressed| dukui_platform::PointerKind::Button { button: Button::Back, pressed };
        let down = pointer_of(Event::from_platform(&platform(kind(true)), 1.0));
        assert_eq!(down.kind(), PointerKind::Mouse);
        assert!(down.buttons().contains(PointerButton::Back));
        let up = pointer_of(Event::from_platform(&platform(kind(false)), 1.0));
        assert_eq!((up.phase(), up.button()), (PointerPhase::Up, Some(PointerButton::Back)));
        assert!(!up.buttons().contains(PointerButton::Back));
    }

    #[test]
    fn what_is_handed_on_to_another_program_is_what_the_platform_said() {
        use dukui_platform::PointerKind as Platform;

        let button = |button, pressed| Platform::Button { button, pressed };
        let scroll = |precise| Platform::Scroll {
            x: 0.0,
            y: 2.0,
            precise,
            phase: dukui_platform::ScrollPhase::Update,
        };
        for kind in [
            Platform::Enter,
            Platform::Leave,
            Platform::Move,
            button(Button::Secondary, true),
            button(Button::Other(280), false),
            scroll(true),
            scroll(false),
        ] {
            let handed = match Event::from_platform(&platform(kind), 1.0) {
                Event::Pointer(pointer) => pointer.to_platform(),
                Event::Scroll(scroll) => Some(scroll.to_platform()),
                other => panic!("{other:?} is of no pointer"),
            };
            assert_eq!(handed, Some(kind));
        }
    }

    #[test]
    fn a_move_names_no_button() {
        let moved =
            pointer_of(Event::from_platform(&platform(dukui_platform::PointerKind::Move), 1.0));
        assert_eq!((moved.phase(), moved.button()), (PointerPhase::Move, None));
    }

    fn scroll_of(event: &Event) -> super::ScrollDelta {
        let Event::Scroll(scroll) = event else { panic!("a scroll is a scroll event") };
        *scroll
    }

    #[test]
    fn a_wheel_s_notches_scroll_by_whole_lines_of_body_text() {
        let kind = |y| dukui_platform::PointerKind::Scroll {
            x: 0.0,
            y,
            precise: false,
            phase: dukui_platform::ScrollPhase::Update,
        };
        let line = f64::from(crate::TextStyle::body().line_height());
        let one = scroll_of(&Event::from_platform(&platform(kind(1.0)), 1.0));
        assert_eq!((one.delta(), one.precise()), (Vector::new(0.0, 3.0 * line), false));
        assert_eq!(one.phase(), ScrollPhase::Update);
        assert_eq!(one.position(), Point::new(300.0, 150.0));
        let half = scroll_of(&Event::from_platform(&platform(kind(-0.5)), 2.0));
        assert_eq!(
            half.delta(),
            Vector::new(0.0, -1.5 * line),
            "a notch is lines at any text size"
        );
        assert_eq!(half.position(), Point::new(150.0, 75.0));
    }

    #[test]
    fn smooth_scrolling_is_precise_and_in_logical_pixels() {
        let smooth = dukui_platform::PointerKind::Scroll {
            x: 1.0,
            y: 30.0,
            precise: true,
            phase: dukui_platform::ScrollPhase::Update,
        };
        let scroll = scroll_of(&Event::from_platform(&platform(smooth), 2.0));
        assert!(scroll.precise());
        assert_eq!(scroll.delta(), Vector::new(0.5, 15.0));
    }

    #[test]
    fn the_phases_of_the_fingers_reach_the_widget() {
        for (told, heard) in [
            (dukui_platform::ScrollPhase::Begin, ScrollPhase::Begin),
            (dukui_platform::ScrollPhase::Update, ScrollPhase::Update),
            (dukui_platform::ScrollPhase::End, ScrollPhase::End),
        ] {
            let kind =
                dukui_platform::PointerKind::Scroll { x: 0.0, y: 1.0, precise: true, phase: told };
            assert_eq!(scroll_of(&Event::from_platform(&platform(kind), 1.0)).phase(), heard);
        }
    }

    #[test]
    fn a_scroll_carries_the_time_the_platform_told() {
        let kind = dukui_platform::PointerKind::Scroll {
            x: 0.0,
            y: 1.0,
            precise: true,
            phase: dukui_platform::ScrollPhase::End,
        };
        let scroll = scroll_of(&Event::from_platform(&platform(kind), 1.0));
        assert_eq!(scroll.time(), Duration::from_millis(4));
    }

    #[test]
    fn a_key_keeps_what_the_platform_says_and_has_no_position() {
        let key = dukui_platform::KeyEvent {
            window: WindowId(1),
            key: Key::Character("a".to_owned()),
            code: 30,
            text: Some("a".to_owned()),
            latin: Some('a'),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
            time: Duration::from_millis(4),
        };
        let event = Event::from_platform_key(&key, KeySet::default());
        assert_eq!(event.position(), None);
        let Event::Key(key) = event else { panic!("a key is a key event") };
        assert_eq!(
            (key.key(), key.code(), key.text(), key.phase()),
            (&Key::Character("a".to_owned()), KeyCode::KeyA, Some("a"), KeyPhase::Down)
        );
    }

    #[test]
    fn the_leave_event_is_a_leave_and_moves_with_its_position() {
        let left = Event::left();
        assert!(left.is_leave());
        assert_eq!(left.at(Point::new(2.0, 3.0)).position(), Some(Point::new(2.0, 3.0)));
    }
}
