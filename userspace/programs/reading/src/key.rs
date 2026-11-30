// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The reader key: Caps Lock or Insert, as in NVDA and in Orca's laptop
//! layout (ADR 0324).
//!
//! Held, it makes the keys pressed with it the reader's, which no
//! program receives. Pressed twice within [`DOUBLE`] it is itself, for
//! the program: Caps Lock still locks capitals, a little slower.
//!
//! Whoever reads the keyboard keeps one [`ReaderKey`] and gives it
//! every key first, while a reader listens: consoled for the consoles,
//! windowd for the desktop.

use std::time::{Duration, Instant};

use radix_abi::input::{KEY_CAPSLOCK, KEY_INSERT, PRESSED, RELEASED, REPEATED};

/// How soon a second press of the reader key passes it to the program.
pub const DOUBLE: Duration = Duration::from_millis(400);

/// What [`ReaderKey::key`] made of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pressed {
    /// It was the reader's and asks for nothing: the reader key itself,
    /// or a key let go while it is held. Nothing else sees it.
    Taken,
    /// It was pressed with the reader key held, and asks the reader for
    /// what the key of this code does. Nothing else sees it.
    Command(u16),
    /// It goes on to the program, as usual.
    Passed,
    /// The reader key pressed twice: it goes on as itself.
    Itself,
}

/// The reader key's state.
#[derive(Debug, Default)]
pub struct ReaderKey {
    held: bool,
    /// When the reader key was last pressed with no key after it.
    last_alone: Option<Instant>,
}

impl ReaderKey {
    /// Whether the reader key is held now.
    pub fn held(&self) -> bool {
        self.held
    }

    /// Takes the key `code` going `value` (input(2)) at `now`.
    pub fn key(&mut self, code: u16, value: u16, now: Instant) -> Pressed {
        let pressed = value == PRESSED;
        if matches!(code, KEY_CAPSLOCK | KEY_INSERT) {
            if value == RELEASED {
                self.held = false;
                return Pressed::Taken;
            }
            if !pressed {
                return Pressed::Taken;
            }
            if self.last_alone.is_some_and(|at| now.duration_since(at) < DOUBLE) {
                self.last_alone = None;
                self.held = false;
                return Pressed::Itself;
            }
            self.held = true;
            self.last_alone = Some(now);
            return Pressed::Taken;
        }
        if pressed || (self.held && value == REPEATED) {
            self.last_alone = None;
        }
        if !self.held {
            return Pressed::Passed;
        }
        if pressed || value == REPEATED { Pressed::Command(code) } else { Pressed::Taken }
    }
}

#[cfg(test)]
mod tests {
    use radix_abi::input::{KEY_A, KEY_UP};

    use super::*;

    #[test]
    fn keys_pressed_with_the_reader_key_held_are_commands() {
        let mut key = ReaderKey::default();
        let now = Instant::now();
        assert_eq!(key.key(KEY_UP, PRESSED, now), Pressed::Passed);
        assert_eq!(key.key(KEY_CAPSLOCK, PRESSED, now), Pressed::Taken);
        assert!(key.held());
        assert_eq!(key.key(KEY_UP, PRESSED, now), Pressed::Command(KEY_UP));
        assert_eq!(key.key(KEY_UP, REPEATED, now), Pressed::Command(KEY_UP));
        assert_eq!(key.key(KEY_UP, RELEASED, now), Pressed::Taken);
        assert_eq!(key.key(KEY_CAPSLOCK, REPEATED, now), Pressed::Taken);
        assert_eq!(key.key(KEY_CAPSLOCK, RELEASED, now), Pressed::Taken);
        assert!(!key.held());
        assert_eq!(key.key(KEY_UP, PRESSED, now), Pressed::Passed);
    }

    #[test]
    fn the_reader_key_pressed_twice_quickly_is_itself() {
        let mut key = ReaderKey::default();
        let now = Instant::now();
        assert_eq!(key.key(KEY_INSERT, PRESSED, now), Pressed::Taken);
        assert_eq!(key.key(KEY_INSERT, RELEASED, now), Pressed::Taken);
        assert_eq!(key.key(KEY_INSERT, PRESSED, now + DOUBLE / 2), Pressed::Itself);
        assert!(!key.held());
    }

    #[test]
    fn a_second_press_after_a_command_or_a_while_is_no_double_press() {
        let mut key = ReaderKey::default();
        let now = Instant::now();
        assert_eq!(key.key(KEY_CAPSLOCK, PRESSED, now), Pressed::Taken);
        assert_eq!(key.key(KEY_A, PRESSED, now), Pressed::Command(KEY_A));
        assert_eq!(key.key(KEY_CAPSLOCK, RELEASED, now), Pressed::Taken);
        assert_eq!(key.key(KEY_CAPSLOCK, PRESSED, now), Pressed::Taken);
        assert_eq!(key.key(KEY_CAPSLOCK, RELEASED, now), Pressed::Taken);
        assert_eq!(key.key(KEY_CAPSLOCK, PRESSED, now + DOUBLE * 2), Pressed::Taken);
        assert!(key.held());
    }
}
