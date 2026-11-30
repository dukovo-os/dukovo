// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What a key is to the walk. The keys that move through it are the
//! same on every keyboard; a letter or a number is what the key types
//! in the layout the desktop has, with Shift or without: on a keyboard
//! whose numbers take Shift, the number's key is the number.

use keymap::{Keymap, Sym};
use radix_abi::input::{
    KEY_BACKSPACE, KEY_ENTER, KEY_ESC, KEY_KP1, KEY_KP2, KEY_KP3, KEY_KP4, KEY_KPENTER, KEY_SPACE,
};

use crate::walk::Key;

/// The layout the desktop types in: the one the system's setting
/// names, or the built-in one where the setting names a layout the
/// person made, as windowd(1) has it.
pub fn layout() -> Keymap {
    let name = keymap::chosen().unwrap_or_else(|_| keymap::DEFAULT.to_owned());
    Keymap::builtin(&name).or_else(|| Keymap::builtin(keymap::DEFAULT)).unwrap_or_default()
}

/// What the key `code` is to the walk in `layout`, if anything.
pub fn key(layout: &Keymap, code: u32) -> Option<Key> {
    let code = u16::try_from(code).ok()?;
    match code {
        KEY_SPACE | KEY_ENTER | KEY_KPENTER => return Some(Key::On),
        KEY_BACKSPACE => return Some(Key::Back),
        KEY_ESC => return Some(Key::End),
        KEY_KP1 => return Some(Key::Typed('1')),
        KEY_KP2 => return Some(Key::Typed('2')),
        KEY_KP3 => return Some(Key::Typed('3')),
        KEY_KP4 => return Some(Key::Typed('4')),
        _ => {}
    }
    [false, true].into_iter().find_map(|shift| match layout.sym(code, shift, false, false) {
        Sym::Char(typed) if typed.is_ascii_alphanumeric() => {
            Some(Key::Typed(typed.to_ascii_lowercase()))
        }
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use radix_abi::input::{KEY_1, KEY_2, KEY_F1, KEY_LEFTSHIFT, KEY_N, KEY_Y, KEY_Z};

    use super::*;

    #[test]
    fn the_keys_that_move_are_the_same_in_every_layout() {
        for name in ["us", "de", "fr"] {
            let layout = Keymap::builtin(name).unwrap();
            assert_eq!(key(&layout, u32::from(KEY_SPACE)), Some(Key::On));
            assert_eq!(key(&layout, u32::from(KEY_ENTER)), Some(Key::On));
            assert_eq!(key(&layout, u32::from(KEY_KPENTER)), Some(Key::On));
            assert_eq!(key(&layout, u32::from(KEY_BACKSPACE)), Some(Key::Back));
            assert_eq!(key(&layout, u32::from(KEY_ESC)), Some(Key::End));
            assert_eq!(key(&layout, u32::from(KEY_KP3)), Some(Key::Typed('3')));
        }
    }

    #[test]
    fn a_letter_is_what_the_key_types_in_the_layout() {
        let us = Keymap::builtin("us").unwrap();
        assert_eq!(key(&us, u32::from(KEY_Y)), Some(Key::Typed('y')));
        assert_eq!(key(&us, u32::from(KEY_N)), Some(Key::Typed('n')));
        // A German keyboard has Z where Y is, and Y where Z is.
        let de = Keymap::builtin("de").unwrap();
        assert_eq!(key(&de, u32::from(KEY_Y)), Some(Key::Typed('z')));
        assert_eq!(key(&de, u32::from(KEY_Z)), Some(Key::Typed('y')));
    }

    #[test]
    fn a_number_that_takes_shift_is_its_key_alone() {
        let us = Keymap::builtin("us").unwrap();
        assert_eq!(key(&us, u32::from(KEY_1)), Some(Key::Typed('1')));
        // A French keyboard types & and e-acute on these keys, and the
        // numbers with Shift.
        let fr = Keymap::builtin("fr").unwrap();
        assert_eq!(key(&fr, u32::from(KEY_1)), Some(Key::Typed('1')));
        assert_eq!(key(&fr, u32::from(KEY_2)), Some(Key::Typed('2')));
    }

    #[test]
    fn other_keys_are_nothing_to_the_walk() {
        let us = Keymap::builtin("us").unwrap();
        assert_eq!(key(&us, u32::from(KEY_F1)), None);
        assert_eq!(key(&us, u32::from(KEY_LEFTSHIFT)), None);
        assert_eq!(key(&us, 70_000), None);
    }
}
