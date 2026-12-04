// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Keys, from the firmware's keyboard and from the serial ports.
//!
//! The menu's `Key` is the same whichever way it came; each source is read
//! without waiting, every 10 ms, as the program's loop comes round. A
//! machine with no console input (a server with only a serial port) has
//! the ports alone.

use alloc::vec::Vec;

use boot_manager::menu::Key;
use efiapi::input::{Key as Stroke, Keyboard, scan};

use crate::serial::Ports;

/// The keyboard the firmware has, if it has one.
pub struct Input<'fw> {
    keyboard: Option<Keyboard<'fw>>,
}

impl<'fw> Input<'fw> {
    /// Reads from `keyboard`, and from the ports where [`Input::poll`] is
    /// given them.
    pub fn new(keyboard: Option<Keyboard<'fw>>) -> Input<'fw> {
        Input { keyboard }
    }

    /// Whether Shift is held as the computer starts, as far as the
    /// firmware says.
    pub fn shift_held(&mut self) -> bool {
        self.keyboard.as_mut().is_some_and(|keyboard| keyboard.shift_held().unwrap_or(false))
    }

    /// The keys that came since the last call. `elapsed_ms` is the time
    /// since then, for a serial port's lone ESC. During the hidden second,
    /// `hidden`, a held Shift is a key too.
    pub fn poll(&mut self, ports: &mut Ports<'_>, elapsed_ms: u32, hidden: bool) -> Vec<Key> {
        let mut keys = Vec::new();
        if let Some(keyboard) = &mut self.keyboard {
            if hidden && keyboard.shift_held().unwrap_or(false) {
                keys.push(Key::ShiftHeld);
            }
            while let Ok(Some(stroke)) = keyboard.read_key() {
                keys.extend(key_of(&stroke));
            }
        }
        ports.poll(elapsed_ms, &mut |key| keys.push(key));
        keys
    }
}

/// The menu's key for a stroke, if it has one.
fn key_of(stroke: &Stroke) -> Option<Key> {
    if is_speech(stroke) {
        return Some(Key::Speech);
    }
    match stroke.scan_code {
        scan::UP => Some(Key::Up),
        scan::DOWN => Some(Key::Down),
        scan::LEFT => Some(Key::Left),
        scan::RIGHT => Some(Key::Right),
        scan::HOME => Some(Key::Home),
        scan::END => Some(Key::End),
        scan::DELETE => Some(Key::Delete),
        scan::ESCAPE => Some(Key::Esc),
        scan::F4 => Some(Key::F4),
        0 => match stroke.character? {
            '\r' | '\n' => Some(Key::Enter),
            '\u{8}' => Some(Key::Backspace),
            c if c.is_control() => None,
            c => Some(Key::Char(c)),
        },
        _ => None,
    }
}

/// Whether the stroke is Ctrl+Alt+S, which turns speech on or off (design
/// 1.2 step 1c, 2). Firmware gives the S as itself or as the control
/// character Ctrl+S types (0x13). A firmware that does not say which
/// modifier keys are held, with Simple Text Input alone, gives only the
/// control character, so Ctrl+S is enough there: no other key of the menu
/// is a control character.
fn is_speech(stroke: &Stroke) -> bool {
    stroke.scan_code == 0
        && match stroke.character {
            Some('s' | 'S') => stroke.control_alt_held(),
            Some('\u{13}') => stroke.control_alt_held() || !stroke.modifiers_known(),
            _ => false,
        }
}
