// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys by their place on the keyboard.
//!
//! The window server sends each key as the Linux evdev key code of its
//! place (`linux/input-event-codes.h`), whatever letter the person's
//! layout prints there. The games read those places, so W A S D are the
//! same four keys on a French keyboard and no keyboard layout library is
//! needed. The names below say which key a place is on a US layout.

/// A key's place on the keyboard, as its Linux evdev key code.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Key(pub u32);

impl Key {
    /// The Escape key.
    pub const ESCAPE: Key = Key(1);
    /// The Tab key.
    pub const TAB: Key = Key(15);
    /// The key that types Q on a US layout.
    pub const Q: Key = Key(16);
    /// The key that types W on a US layout.
    pub const W: Key = Key(17);
    /// The key that types R on a US layout.
    pub const R: Key = Key(19);
    /// The key that types T on a US layout.
    pub const T: Key = Key(20);
    /// The key that types Y on a US layout.
    pub const Y: Key = Key(21);
    /// The key that types P on a US layout.
    pub const P: Key = Key(25);
    /// The Enter key of the main block.
    pub const ENTER: Key = Key(28);
    /// The key that types A on a US layout.
    pub const A: Key = Key(30);
    /// The key that types S on a US layout.
    pub const S: Key = Key(31);
    /// The key that types D on a US layout.
    pub const D: Key = Key(32);
    /// The key that types F on a US layout.
    pub const F: Key = Key(33);
    /// The key that types H on a US layout.
    pub const H: Key = Key(35);
    /// The key that types L on a US layout.
    pub const L: Key = Key(38);
    /// The key that types Z on a US layout.
    pub const Z: Key = Key(44);
    /// The key that types N on a US layout.
    pub const N: Key = Key(49);
    /// The Control key at the left of the bottom row.
    pub const LEFT_CTRL: Key = Key(29);
    /// The Control key at the right of the bottom row.
    pub const RIGHT_CTRL: Key = Key(97);
    /// The Shift key at the left of the bottom letter row.
    pub const LEFT_SHIFT: Key = Key(42);
    /// The Shift key at the right of the bottom letter row.
    pub const RIGHT_SHIFT: Key = Key(54);
    /// The space bar.
    pub const SPACE: Key = Key(57);
    /// The F11 function key.
    pub const F11: Key = Key(87);
    /// The Enter key of the number pad.
    pub const KEYPAD_ENTER: Key = Key(96);
    /// The Home key.
    pub const HOME: Key = Key(102);
    /// The Up arrow key.
    pub const UP: Key = Key(103);
    /// The Left arrow key.
    pub const LEFT: Key = Key(105);
    /// The Right arrow key.
    pub const RIGHT: Key = Key(106);
    /// The End key.
    pub const END: Key = Key(107);
    /// The Down arrow key.
    pub const DOWN: Key = Key(108);
    /// The number pad's 8 key, which turns Meander's snake up.
    pub const KEYPAD_8: Key = Key(72);
    /// The number pad's 4 key, which turns Meander's snake left.
    pub const KEYPAD_4: Key = Key(75);
    /// The number pad's 6 key, which turns Meander's snake right.
    pub const KEYPAD_6: Key = Key(77);
    /// The number pad's 2 key, which turns Meander's snake down.
    pub const KEYPAD_2: Key = Key(80);
}

#[cfg(test)]
mod tests {
    use super::Key;

    #[test]
    fn every_key_has_a_place_of_its_own() {
        let keys = [
            Key::ESCAPE,
            Key::TAB,
            Key::Q,
            Key::W,
            Key::R,
            Key::T,
            Key::Y,
            Key::P,
            Key::ENTER,
            Key::A,
            Key::S,
            Key::D,
            Key::F,
            Key::H,
            Key::L,
            Key::Z,
            Key::N,
            Key::LEFT_CTRL,
            Key::RIGHT_CTRL,
            Key::LEFT_SHIFT,
            Key::RIGHT_SHIFT,
            Key::SPACE,
            Key::F11,
            Key::KEYPAD_ENTER,
            Key::HOME,
            Key::UP,
            Key::LEFT,
            Key::RIGHT,
            Key::END,
            Key::DOWN,
            Key::KEYPAD_8,
            Key::KEYPAD_4,
            Key::KEYPAD_6,
            Key::KEYPAD_2,
        ];
        let places: std::collections::HashSet<_> = keys.into_iter().collect();
        assert_eq!(places.len(), keys.len());
    }

    #[test]
    fn a_key_is_the_evdev_code_the_window_server_sends() {
        assert_eq!(Key::W, Key(17));
        assert_eq!(Key::KEYPAD_ENTER, Key(96));
    }
}
