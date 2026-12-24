// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the machine has to point with, which says what of the mouse's page
//! is there, and whether it has a backlight, which says whether the
//! display's page has a brightness. The pointing devices are read from the
//! kernel's account of its input devices, _/kernel/class/input/state_
//! (radix-sysfs(5)), which any program may read and which opens no device.
//! What a device is, the `input` library says, as it does for inputd(8) and
//! `hardware inputs`.

use std::path::Path;

use input::abi::INPUT_PROP_POINTING_STICK;
use input::kind::{self, Has, Kinds};

/// The kernel's account of the input devices.
pub const STATE: &str = "/kernel/class/input/state";

/// The most of the account that is read, far more than the devices of any
/// machine take.
const MOST: u64 = 64 * 1024;

/// The devices there are that some rows need.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Machine {
    /// Whether there is a touchpad.
    pub touchpad: bool,
    /// Whether there is a pointing stick.
    pub stick: bool,
    /// Whether there is a backlight whose brightness can be set.
    pub backlight: bool,
}

impl Machine {
    /// What the account at `state` names; nothing if it cannot be read.
    #[must_use]
    pub fn of(state: &Path) -> Machine {
        let mut text = String::new();
        let read = std::fs::File::open(state).and_then(|file| {
            std::io::Read::read_to_string(&mut std::io::Read::take(file, MOST), &mut text)
        });
        match read {
            Ok(_) => Machine::listed(&text),
            Err(_) => Machine::default(),
        }
    }

    /// This with a backlight if the kernel's folder of them, `folder`,
    /// names one.
    #[must_use]
    pub fn with_backlight(self, folder: &Path) -> Machine {
        let backlight = std::fs::read_dir(folder).is_ok_and(|mut entries| entries.next().is_some());
        Machine { backlight, ..self }
    }

    /// What the lines of the account `text` name.
    fn listed(text: &str) -> Machine {
        let mut machine = Machine::default();
        for line in text.lines().filter(|line| line.starts_with("device ")) {
            // A device's own name comes last and may hold anything.
            let words = line.split(" name=").next().unwrap_or_default();
            let bits = |key: &str| {
                let found = words.split(' ').find_map(|word| {
                    word.strip_prefix(key).and_then(|rest| rest.strip_prefix('='))
                });
                bytes(found.unwrap_or_default())
            };
            let has = Has {
                keys: bits("key"),
                moves: bits("rel"),
                places: bits("abs"),
                switches: bits("sw"),
                props: bits("prop"),
            };
            machine.touchpad |= has.kinds().is(Kinds::TOUCHPAD);
            machine.stick |= kind::has(&has.props, INPUT_PROP_POINTING_STICK);
        }
        machine
    }
}

/// The bytes that `hex` writes, two digits each; none where it is wrong.
fn bytes(hex: &str) -> Vec<u8> {
    let byte = |pair: &[u8]| {
        let digits = std::str::from_utf8(pair).ok().filter(|digits| digits.len() == 2)?;
        u8::from_str_radix(digits, 16).ok()
    };
    let bytes: Option<Vec<u8>> = hex.as_bytes().chunks(2).map(byte).collect();
    bytes.unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fmt::Write as _;

    use input::abi::{
        ABS_MT_POSITION_X, ABS_MT_POSITION_Y, ABS_MT_SLOT, ABS_X, ABS_Y, BTN_LEFT, BTN_TOOL_FINGER,
        BTN_TOUCH, INPUT_PROP_BUTTONPAD, INPUT_PROP_POINTER, REL_X, REL_Y,
    };

    use super::*;

    fn hex(codes: &[u16]) -> String {
        let mut bytes = Vec::new();
        for &code in codes {
            let at = usize::from(code / 8);
            bytes.resize(bytes.len().max(at + 1), 0u8);
            bytes[at] |= 1 << (code % 8);
        }
        bytes.iter().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
    }

    /// The account of a machine with a mouse, a touchpad if `pad`, and a
    /// pointing stick if `stick`.
    pub(crate) fn account(pad: bool, stick: bool) -> String {
        let mouse = |props: &[u16]| {
            format!("key={} rel={} prop={}", hex(&[BTN_LEFT]), hex(&[REL_X, REL_Y]), hex(props))
        };
        let mut text = format!("hub hold=0 readers=1\ndevice 0 {} name=touchpad\n", mouse(&[]));
        if pad {
            let keys = hex(&[BTN_LEFT, BTN_TOOL_FINGER, BTN_TOUCH]);
            let places = hex(&[ABS_X, ABS_Y, ABS_MT_SLOT, ABS_MT_POSITION_X, ABS_MT_POSITION_Y]);
            let props = hex(&[INPUT_PROP_POINTER, INPUT_PROP_BUTTONPAD]);
            text += &format!("device 1 key={keys} abs={places} prop={props} name=Pad\n");
        }
        if stick {
            text += &format!("device 2 {} name=Stick\n", mouse(&[INPUT_PROP_POINTING_STICK]));
        }
        text
    }

    #[test]
    fn a_touchpad_and_a_stick_are_known_by_what_they_have_and_not_by_their_names() {
        for (pad, stick) in [(false, false), (true, false), (false, true), (true, true)] {
            let machine = Machine::listed(&account(pad, stick));
            assert_eq!(machine, Machine { touchpad: pad, stick, backlight: false });
        }
        assert_eq!(Machine::of(Path::new("/nowhere")), Machine::default());
        assert_eq!(Machine::listed("device 1 prop=zz key=1 name=x"), Machine::default());
    }
}
