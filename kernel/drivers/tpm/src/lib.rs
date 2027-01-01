// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A TPM 2.0 (Phase 21, ADR 0972), through one of the two register
//! interfaces of the TCG PC Client Platform TPM Profile: the FIFO of
//! [`tis`], which discrete chips have, and the command response buffer of
//! [`crb`], which firmware TPMs have. Each takes a whole command and gives
//! back a whole answer ([`Transport`]), in one buffer of the caller's.
//!
//! Neither interface uses an interrupt. A wait polls: every 50 µs for the
//! first millisecond, then every 1 ms, and every 5 ms after 100 ms
//! ([`Registers::wait_us`], which may sleep).
//!
//! [`command`] has the commands the kernel sends itself. Nothing the chip
//! says is trusted: an answer's length is checked against the buffer before
//! it is used.
//!
//! The crate has no `unsafe` code and allocates nothing: the kernel reaches
//! the registers for it ([`Registers`]). Its tests run it against a model of
//! each interface.

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

pub mod command;
pub mod crb;
#[cfg(test)]
mod tests;
pub mod tis;

use core::fmt;

/// The most bytes of a command or an answer.
pub const BUFFER_SIZE: usize = 4096;

/// The bytes of the header every command and answer begins with: tag, size
/// and command or response code.
pub const HEADER_SIZE: usize = 10;

/// The interface timeouts of the profile (its table of timeouts), in µs.
pub(crate) const TIMEOUT_A_US: u64 = 750_000;
pub(crate) const TIMEOUT_B_US: u64 = 2_000_000;
pub(crate) const TIMEOUT_C_US: u64 = 750_000;
pub(crate) const TIMEOUT_D_US: u64 = 750_000;
/// How long a command may run before it is canceled: a chip may take over a
/// minute to make an RSA key.
pub(crate) const COMMAND_TIMEOUT_US: u64 = 120_000_000;

/// A window of the TPM's registers or of one of its buffers, with the
/// kernel's clock. Offsets are within the window, and the driver keeps them
/// inside what the window was made for; 32-bit accesses are at multiples
/// of 4.
pub trait Registers {
    /// Reads a byte.
    fn read8(&self, at: usize) -> u8;
    /// Reads 32 bits.
    fn read32(&self, at: usize) -> u32;
    /// Writes a byte.
    fn write8(&self, at: usize, value: u8);
    /// Writes 32 bits.
    fn write32(&self, at: usize, value: u32);
    /// A clock that only goes forward, in µs.
    fn now_us(&self) -> u64;
    /// Waits at least `us` µs; it may sleep.
    fn wait_us(&self, us: u64);

    /// Runs the ACPI method that starts a command, where the platform has
    /// one (`_DSM` function 1 of the TPM's device). Returns whether the
    /// firmware took it.
    fn acpi_start(&self) -> bool {
        false
    }

    /// Fills `out` from the start of the window.
    fn copy_in(&self, out: &mut [u8]) {
        let (words, rest) = out.as_chunks_mut::<4>();
        let tail = words.len() * 4;
        for (index, word) in words.iter_mut().enumerate() {
            *word = self.read32(index * 4).to_le_bytes();
        }
        for (at, byte) in rest.iter_mut().enumerate() {
            *byte = self.read8(tail + at);
        }
    }

    /// Writes `bytes` to the start of the window.
    fn copy_out(&self, bytes: &[u8]) {
        let (words, rest) = bytes.as_chunks::<4>();
        let tail = words.len() * 4;
        for (index, word) in words.iter().enumerate() {
            self.write32(index * 4, u32::from_le_bytes(*word));
        }
        for (at, &byte) in rest.iter().enumerate() {
            self.write8(tail + at, byte);
        }
    }
}

/// A TPM a command can be sent to.
pub trait Transport {
    /// Sends the command in the first `len` bytes of `buffer` and puts the
    /// answer at its start, whose length this returns: at least
    /// [`HEADER_SIZE`] and what the answer's own size field says.
    ///
    /// # Errors
    ///
    /// [`Error`] says how the chip or its interface failed. The buffer then
    /// holds nothing of use.
    fn transmit(&mut self, buffer: &mut [u8], len: usize) -> Result<usize, Error>;
}

/// Why a command got no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nothing answers at the registers.
    NoDevice,
    /// The chip did not go on in the time it has; a command that ran was
    /// canceled.
    TimedOut,
    /// The command is longer than the chip's buffer, or shorter than a
    /// header.
    BadCommand,
    /// The chip stopped taking a command before its last byte, or wanted
    /// more after it.
    NotTaken,
    /// The answer's size field is not one an answer can have, or not what
    /// the chip sent.
    BadAnswer,
    /// The chip sent less than its answer's size field says.
    ShortAnswer,
    /// The chip says it is in its error state.
    Failed,
    /// The firmware did not start the command.
    NotStarted,
    /// The chip is a TPM 1.2.
    Version12,
    /// The chip answered with this response code, not success.
    Refused(u32),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoDevice => f.write_str("nothing answers at its registers"),
            Error::TimedOut => f.write_str("it did not answer in time"),
            Error::BadCommand => f.write_str("the command does not fit"),
            Error::NotTaken => f.write_str("it did not take the whole command"),
            Error::BadAnswer => f.write_str("its answer's size is wrong"),
            Error::ShortAnswer => f.write_str("its answer broke off"),
            Error::Failed => f.write_str("it is in its error state"),
            Error::NotStarted => f.write_str("the firmware did not start the command"),
            Error::Version12 => f.write_str("it is a TPM 1.2"),
            Error::Refused(code) => write!(f, "it answered response code {code:#x}"),
        }
    }
}

/// Polls `ready` until it holds or `limit_us` µs have passed.
pub(crate) fn wait_for(
    registers: &impl Registers,
    limit_us: u64,
    mut ready: impl FnMut() -> bool,
) -> Result<(), Error> {
    let start = registers.now_us();
    loop {
        // The time is read first, so that a thread that was kept from
        // running looks once more before it gives up.
        let waited = registers.now_us().saturating_sub(start);
        if ready() {
            return Ok(());
        }
        if waited >= limit_us {
            return Err(Error::TimedOut);
        }
        registers.wait_us(match waited {
            0..1_000 => 50,
            1_000..100_000 => 1_000,
            _ => 5_000,
        });
    }
}

/// The length the header at the start of `answer` gives, if an answer in a
/// buffer of `room` bytes can have it.
pub(crate) fn answer_size(answer: &[u8], room: usize) -> Result<usize, Error> {
    let size = answer.get(2..6).and_then(|bytes| bytes.try_into().ok()).ok_or(Error::BadAnswer)?;
    let size = u32::from_be_bytes(size) as usize;
    if (HEADER_SIZE..=room).contains(&size) { Ok(size) } else { Err(Error::BadAnswer) }
}
