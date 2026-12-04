// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The PC speaker: a tone from the timer chip's channel 2 (design 3.6.4).
//!
//! The stick's menu plays its rising tune as the menu shows, as GRUB's
//! `play` does (ADR 0324). The firmware has no service for sound, so this
//! writes the timer chip and the speaker's gate directly, which the
//! processor allows a UEFI image: a firmware runs at the highest privilege.

use core::arch::asm;

use crate::event::stall;
use crate::{Firmware, Result, Status};

/// The timer chip's input clock in hertz.
const TIMER_CLOCK: u32 = 1_193_182;

/// The timer chip's mode register.
const TIMER_MODE: u16 = 0x43;

/// The timer chip's channel 2 counter, which drives the speaker.
const TIMER_CHANNEL_2: u16 = 0x42;

/// The register whose bit 0 gates channel 2 and bit 1 connects it to the
/// speaker.
const SPEAKER_CONTROL: u16 = 0x61;

/// Channel 2, low then high byte of the counter, square wave, binary.
const CHANNEL_2_SQUARE_WAVE: u8 = 0xB6;

/// The gate and the speaker connection.
const SPEAKER_ON: u8 = 0b11;

/// Plays `hertz` for `milliseconds`, then silence.
///
/// # Errors
///
/// `EFI_INVALID_PARAMETER` for a pitch the timer cannot make: the divisor
/// of its clock has 16 bits, so 19 Hz up to the clock.
pub fn tone(firmware: &Firmware, hertz: u32, milliseconds: u32) -> Result<()> {
    // A divisor of 0 is 65536 to the timer chip, not a high pitch.
    let divisor = TIMER_CLOCK
        .checked_div(hertz)
        .filter(|&divisor| divisor != 0)
        .ok_or(Status::INVALID_PARAMETER)?;
    let [low, high] = u16::try_from(divisor).map_err(|_| Status::INVALID_PARAMETER)?.to_le_bytes();
    out(TIMER_MODE, CHANNEL_2_SQUARE_WAVE);
    out(TIMER_CHANNEL_2, low);
    out(TIMER_CHANNEL_2, high);
    let control = read(SPEAKER_CONTROL);
    out(SPEAKER_CONTROL, control | SPEAKER_ON);
    // `usize` is 64 bits on x86-64, which holds any number of milliseconds a `u32` has.
    let waited = stall(firmware, milliseconds as usize * 1000);
    out(SPEAKER_CONTROL, control & !SPEAKER_ON);
    waited
}

/// Writes a byte to an I/O port.
fn out(port: u16, value: u8) {
    // SAFETY: the ports used are the timer chip's and the speaker's, which
    // nothing else in a boot program touches.
    unsafe { asm!("out dx, al", in("dx") port, in("al") value, options(nomem, nostack)) };
}

/// Reads a byte from an I/O port.
fn read(port: u16) -> u8 {
    let value;
    // SAFETY: as `out`; reading the speaker's register changes nothing.
    unsafe { asm!("in al, dx", in("dx") port, out("al") value, options(nomem, nostack)) };
    value
}
