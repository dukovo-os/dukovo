// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The person's hand: a keyboard, and a pointer that says where it is as a
//! virtual machine's tablet does, both made through `/dev/uinput`.

use std::time::Duration;

use sysapi::linux::uinput::{Axis, Device, EV_ABS, EV_KEY, EV_REL, Spec};

/// Keys and buttons, as evdev numbers them (linux/input-event-codes.h).
pub const LEFT_CTRL: u16 = 29;
pub const LEFT_SHIFT: u16 = 42;
pub const LEFT_META: u16 = 125;
pub const END: u16 = 107;
pub const LEFT: u16 = 0x110;
pub const RIGHT: u16 = 0x111;

/// The relative axes of a wheel: whole notches, and 120ths of one.
const REL_WHEEL: u16 = 8;
const REL_WHEEL_HI_RES: u16 = 11;
const NOTCH: i32 = 120;

const ABS_X: u16 = 0;
const ABS_Y: u16 = 1;

/// The keys of the letters `a` to `z` on a US layout.
const LETTERS: [u16; 26] = [
    30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45,
    21, 44,
];

/// The key of the letter `letter`, from `a` to `z`.
pub fn letter_key(letter: char) -> Option<u16> {
    let at = u32::from(letter).checked_sub(u32::from('a'))?;
    LETTERS.get(usize::try_from(at).ok()?).copied()
}

/// Between the keys of a chord, so that each is its own report as a
/// person's are.
const BETWEEN: Duration = Duration::from_millis(5);

/// The keyboard and the pointer.
#[derive(Debug)]
pub struct Hand {
    pub keyboard: Device,
    pub pointer: Device,
}

impl Hand {
    /// Makes the two devices, the pointer's axes over a screen of `width` by
    /// `height` pixels, so that a value is a pixel.
    pub fn new(width: i32, height: i32) -> Result<Hand, String> {
        let keys: Vec<u16> = (1..=127).collect();
        let keyboard =
            Spec { name: "twin-drive keyboard", keys: &keys, relative: &[], absolute: &[] };
        let axes =
            [Axis { code: ABS_X, maximum: width - 1 }, Axis { code: ABS_Y, maximum: height - 1 }];
        let pointer = Spec {
            name: "twin-drive mouse",
            keys: &[LEFT, RIGHT],
            relative: &[REL_WHEEL, REL_WHEEL_HI_RES],
            absolute: &axes,
        };
        let made = |spec| Device::create(&spec).map_err(|why| format!("/dev/uinput: {why}"));
        Ok(Hand { keyboard: made(keyboard)?, pointer: made(pointer)? })
    }

    /// Puts `key` of the keyboard down, or lets it up.
    pub fn key(&self, key: u16, down: bool) -> Result<(), String> {
        send(&self.keyboard, &[(EV_KEY, key, i32::from(down))])
    }

    /// Presses `key` while `held` are down.
    pub fn chord(&self, held: &[u16], key: u16) -> Result<(), String> {
        for &modifier in held {
            self.key(modifier, true)?;
            std::thread::sleep(BETWEEN);
        }
        self.key(key, true)?;
        std::thread::sleep(BETWEEN);
        self.key(key, false)?;
        for &modifier in held.iter().rev() {
            std::thread::sleep(BETWEEN);
            self.key(modifier, false)?;
        }
        Ok(())
    }

    /// Puts the pointer at the pixel (`x`, `y`) of the screen.
    pub fn point(&self, x: i32, y: i32) -> Result<(), String> {
        send(&self.pointer, &[(EV_ABS, ABS_X, x), (EV_ABS, ABS_Y, y)])
    }

    /// Puts a button of the pointer down, or lets it up.
    pub fn button(&self, button: u16, down: bool) -> Result<(), String> {
        send(&self.pointer, &[(EV_KEY, button, i32::from(down))])
    }

    /// Turns the wheel a notch, towards the person where `down`.
    pub fn wheel(&self, down: bool) -> Result<(), String> {
        let turn = if down { -1 } else { 1 };
        send(&self.pointer, &[(EV_REL, REL_WHEEL, turn), (EV_REL, REL_WHEEL_HI_RES, turn * NOTCH)])
    }
}

fn send(device: &Device, events: &[(u16, u16, i32)]) -> Result<(), String> {
    device.send(events).map_err(|why| format!("the input device: {why}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_letter_has_a_key_of_its_own() {
        assert_eq!(letter_key('a'), Some(30));
        assert_eq!(letter_key('n'), Some(49));
        assert_eq!(letter_key('z'), Some(44));
        assert_eq!(letter_key('A'), None);
        assert_eq!(letter_key(' '), None);
        let mut keys = LETTERS.to_vec();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), 26);
    }
}
