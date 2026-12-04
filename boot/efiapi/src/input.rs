// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The keyboard: Simple Text Input Ex where the firmware offers it, else
//! Simple Text Input (UEFI 2.10, 12.2 and 12.3).
//!
//! Only the extended protocol says which shift keys are down, which the
//! boot manager needs to show the menu when Shift is held at power-on
//! ([`Keyboard::shift_held`]). It is asked to report a Shift key pressed
//! alone, as a stroke with no scan code and no character, which
//! [`Keyboard::read_key`] leaves out. Keys are read without waiting; a
//! program that has nothing else to do waits on [`Keyboard::event`] with
//! [`wait_for_event`](crate::event::wait_for_event).

use core::ptr::NonNull;

use r_efi::protocols::simple_text_input::{self, InputKey};
use r_efi::protocols::simple_text_input_ex::{
    self, KEY_STATE_EXPOSED, KeyData, LEFT_ALT_PRESSED, LEFT_CONTROL_PRESSED, LEFT_SHIFT_PRESSED,
    NUM_LOCK_ACTIVE, RIGHT_ALT_PRESSED, RIGHT_CONTROL_PRESSED, RIGHT_SHIFT_PRESSED,
    SHIFT_STATE_VALID, TOGGLE_STATE_VALID,
};

use crate::event::Event;
use crate::firmware::{Handle, check, open_protocol, system_table};
use crate::{Firmware, Result, Status};

/// The scan codes of keys that have no character (UEFI 2.10, table 12.4).
pub mod scan {
    /// Cursor up.
    pub const UP: u16 = 0x01;
    /// Cursor down.
    pub const DOWN: u16 = 0x02;
    /// Cursor right.
    pub const RIGHT: u16 = 0x03;
    /// Cursor left.
    pub const LEFT: u16 = 0x04;
    /// Home.
    pub const HOME: u16 = 0x05;
    /// End.
    pub const END: u16 = 0x06;
    /// Delete.
    pub const DELETE: u16 = 0x08;
    /// Page up.
    pub const PAGE_UP: u16 = 0x09;
    /// Page down.
    pub const PAGE_DOWN: u16 = 0x0A;
    /// F1; F2 to F10 follow it by one each.
    pub const F1: u16 = 0x0B;
    /// F4, which shows the boot menu.
    pub const F4: u16 = 0x0E;
    /// Escape.
    pub const ESCAPE: u16 = 0x17;
}

/// A key stroke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// The scan code of a key with no character, from [`scan`]; 0 for a
    /// key that has one.
    pub scan_code: u16,
    /// The character the key types, if it types one: Enter is `'\r'`.
    pub character: Option<char>,
    /// The shift keys held when the key was pressed, as the specification's
    /// `EFI_*_PRESSED` bits with `EFI_SHIFT_STATE_VALID` set; 0 when the
    /// firmware offers only Simple Text Input.
    pub shift_state: u32,
}

impl Key {
    /// Whether a Shift key was held, as far as the firmware says.
    pub fn shift_held(&self) -> bool {
        self.modifiers_known()
            && self.shift_state & (LEFT_SHIFT_PRESSED | RIGHT_SHIFT_PRESSED) != 0
    }

    /// Whether a Control key and an Alt key were both held, as far as the
    /// firmware says.
    pub fn control_alt_held(&self) -> bool {
        self.modifiers_known()
            && self.shift_state & (LEFT_CONTROL_PRESSED | RIGHT_CONTROL_PRESSED) != 0
            && self.shift_state & (LEFT_ALT_PRESSED | RIGHT_ALT_PRESSED) != 0
    }

    /// Whether the firmware says which modifier keys were held: only Simple
    /// Text Input Ex does.
    pub fn modifiers_known(&self) -> bool {
        self.shift_state & SHIFT_STATE_VALID != 0
    }

    /// Whether the stroke is a modifier key pressed alone, which the
    /// firmware reports only when asked.
    fn is_modifier_alone(&self) -> bool {
        self.scan_code == 0 && self.character.is_none()
    }
}

/// The keyboard of the console.
pub struct Keyboard<'fw> {
    firmware: &'fw Firmware,
    extended: Option<NonNull<simple_text_input_ex::Protocol>>,
    plain: NonNull<simple_text_input::Protocol>,
    pending: Option<Key>,
}

impl<'fw> Keyboard<'fw> {
    /// The console's keyboard.
    ///
    /// # Errors
    ///
    /// `EFI_NOT_FOUND` when the firmware has no console input.
    pub fn open(firmware: &'fw Firmware) -> Result<Keyboard<'fw>> {
        let table = system_table(firmware);
        let plain = NonNull::new(table.con_in).ok_or(Status::NOT_FOUND)?;
        let extended = Handle::from_raw(table.console_in_handle).and_then(|handle| {
            open_protocol::<simple_text_input_ex::Protocol>(
                firmware,
                handle,
                &simple_text_input_ex::PROTOCOL_GUID,
            )
            .ok()
        });
        if let Some(extended) = extended {
            // `SetState` sets the lock keys with the same word, and the
            // firmware has no call that reads them first, so Num Lock is
            // put on, as PC firmware starts it, and Caps Lock and Scroll
            // Lock off: the number keys then choose an entry as the digits
            // above the letters do. A firmware that refuses still reports
            // Shift together with the next key, which is all `shift_held`
            // then has to go by.
            let mut state = TOGGLE_STATE_VALID | KEY_STATE_EXPOSED | NUM_LOCK_ACTIVE;
            // SAFETY: SetState reads the toggle state it is given.
            let _ = unsafe { (extended.as_ref().set_state)(extended.as_ptr(), &raw mut state) };
        }
        Ok(Keyboard { firmware, extended, plain, pending: None })
    }

    /// The next key stroke, or none when no key waits.
    ///
    /// # Errors
    ///
    /// The firmware's status other than `EFI_NOT_READY`.
    pub fn read_key(&mut self) -> Result<Option<Key>> {
        if let Some(key) = self.pending.take() {
            return Ok(Some(key));
        }
        while let Some(key) = self.read_stroke()? {
            if !key.is_modifier_alone() {
                return Ok(Some(key));
            }
        }
        Ok(None)
    }

    /// Whether a Shift key was pressed among the strokes that wait, which
    /// only the extended protocol can say; without it the answer is no.
    /// The first key that is not a Shift alone comes back from the next
    /// [`Keyboard::read_key`]; the others the look takes are lost.
    ///
    /// # Errors
    ///
    /// The firmware's status other than `EFI_NOT_READY`.
    pub fn shift_held(&mut self) -> Result<bool> {
        if self.extended.is_none() {
            return Ok(false);
        }
        let mut held = self.pending.is_some_and(|key| key.shift_held());
        while let Some(key) = self.read_stroke()? {
            held |= key.shift_held();
            if !key.is_modifier_alone() && self.pending.is_none() {
                self.pending = Some(key);
            }
        }
        Ok(held)
    }

    /// The event the firmware signals when a key waits, to wait on with
    /// [`wait_for_event`](crate::event::wait_for_event).
    pub fn event(&self) -> Event<'fw> {
        let raw = match self.extended {
            // SAFETY: the protocol interface is valid while boot services run.
            Some(extended) => unsafe { extended.as_ref().wait_for_key_ex },
            // SAFETY: as above.
            None => unsafe { self.plain.as_ref().wait_for_key },
        };
        Event::borrowed(self.firmware, raw)
    }

    /// Reads one key stroke from the firmware, extended where it can.
    fn read_stroke(&mut self) -> Result<Option<Key>> {
        let mut data = KeyData::default();
        let status = match self.extended {
            Some(extended) => {
                // SAFETY: ReadKeyStrokeEx fills the key data it is given.
                unsafe { (extended.as_ref().read_key_stroke_ex)(extended.as_ptr(), &raw mut data) }
            }
            None => {
                let mut key = InputKey::default();
                // SAFETY: ReadKeyStroke fills the key it is given.
                let status = unsafe {
                    (self.plain.as_ref().read_key_stroke)(self.plain.as_ptr(), &raw mut key)
                };
                data.key = key;
                status
            }
        };
        if status == Status::NOT_READY {
            return Ok(None);
        }
        check(status)?;
        Ok(Some(Key {
            scan_code: data.key.scan_code,
            character: char::from_u32(u32::from(data.key.unicode_char)).filter(|&c| c != '\0'),
            shift_state: data.key_state.key_shift_state,
        }))
    }
}
