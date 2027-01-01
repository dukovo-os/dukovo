// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The press that gives a window the keyboard
//! ([`Window::first_click`](crate::Window::first_click)).
//!
//! A person who goes back to a window by pressing somewhere in it means the
//! window, and in a game or an editor often not what lies under the pointer.
//! A window with `FirstClick::Ignored` gives such a press, and its release,
//! to no widget. A finger's touch is a press.
//!
//! Which press it was, no event says. windowd gives the window the keyboard
//! and then tells it of the press, both at once; other window servers tell of
//! the press first. So it is the press that finds the window without the
//! keyboard, or the one that comes right after the keyboard with no move of
//! the pointer between them. When a press is ignored that should act, or the
//! other way round, look at the order of `Focus` and `Pointer` in
//! `WAYLAND_DEBUG=1`.

use std::time::Duration;

/// How long after the keyboard the press that brought it is read at most: the
/// two come in one message, which a busy app may read in two parts, and no
/// one goes to a window with the keys and presses in it that fast.
const TOGETHER: u64 = Duration::from_millis(100).as_nanos() as u64;

/// What the window knows of the keyboard, for the next press in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Keyboard {
    /// It has it, as a window does that just opened.
    #[default]
    Here,
    /// Another program's window has it, or none.
    Away,
    /// It was away as a press came, which has the window server give it.
    AskedFor,
    /// It came back at this time, and the pointer has not moved since.
    Came(u64),
}

impl Keyboard {
    /// The keyboard came to the window at `now`.
    pub(super) fn came(&mut self, now: u64) {
        *self = match self {
            Keyboard::Away => Keyboard::Came(now),
            Keyboard::Came(_) | Keyboard::Here | Keyboard::AskedFor => Keyboard::Here,
        };
    }

    /// Whether another program's window has it, or none.
    #[cfg(feature = "testing")]
    pub(super) fn is_away(self) -> bool {
        self == Keyboard::Away
    }

    /// The keyboard went from the window.
    pub(super) fn left(&mut self) {
        *self = Keyboard::Away;
    }

    /// The pointer moved in the window: the next press is one of its own.
    pub(super) fn pointer_moved(&mut self) {
        if matches!(self, Keyboard::Came(_)) {
            *self = Keyboard::Here;
        }
    }

    /// A press came down at `now`. Returns whether it is the one that gives
    /// the window the keyboard.
    pub(super) fn pressed(&mut self, now: u64) -> bool {
        let (next, gives) = match *self {
            Keyboard::Away => (Keyboard::AskedFor, true),
            Keyboard::Came(at) => (Keyboard::Here, now.saturating_sub(at) <= TOGETHER),
            // Where a press did not bring the keyboard, the next one acts:
            // no window is ever dead to the pointer.
            Keyboard::AskedFor | Keyboard::Here => (Keyboard::Here, false),
        };
        *self = next;
        gives
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn away() -> Keyboard {
        let mut keyboard = Keyboard::default();
        keyboard.left();
        keyboard
    }

    #[test]
    fn the_press_that_brings_the_keyboard_is_known_in_either_order() {
        let mut keyboard_first = away();
        keyboard_first.came(5 * MS);
        assert!(keyboard_first.pressed(6 * MS));
        assert!(!keyboard_first.pressed(7 * MS), "the next one acts");

        let mut press_first = away();
        assert!(press_first.pressed(5 * MS));
        press_first.came(6 * MS);
        assert!(!press_first.pressed(7 * MS), "the next one acts");
    }

    #[test]
    fn a_press_after_the_keys_brought_the_window_forward_acts() {
        let mut moved = away();
        moved.came(5 * MS);
        moved.pointer_moved();
        assert!(!moved.pressed(6 * MS));

        let mut later = away();
        later.came(5 * MS);
        assert!(!later.pressed(5 * MS + TOGETHER + 1));
    }

    #[test]
    fn a_window_that_never_gets_the_keyboard_ignores_one_press_and_no_more() {
        let mut keyboard = away();
        assert!(keyboard.pressed(5 * MS));
        assert!(!keyboard.pressed(900 * MS));
    }

    #[test]
    fn a_new_window_ignores_no_press() {
        assert!(!Keyboard::default().pressed(5 * MS));
    }
}
