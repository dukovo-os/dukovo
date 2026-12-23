// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The E610's admin command interface, through which its firmware is asked
//! everything about the link and the module: a descriptor of 8 words in the
//! HIDA registers and a buffer in HIBA, started by HICR (FreeBSD's
//! `ixgbe_aci_send_cmd`).

use radix_hw::Mmio;
use radix_nic::{Delay, wait_for};

const HICR: usize = 0x8_2048;
const BUFFER: usize = 0x8_4000;
const DESCRIPTOR: usize = 0x8_5000;
/// Where an answer that takes a while is.
const LATE_DESCRIPTOR: usize = 0x8_5020;
/// Past the last of the registers.
pub(super) const END: usize = LATE_DESCRIPTOR + 32;

/// HICR's bits: the interface is on, a command is waiting, the answer is in,
/// and the late answer is in.
const HICR_EN: u32 = 1 << 0;
const HICR_C: u32 = 1 << 1;
const HICR_SV: u32 = 1 << 2;
const HICR_EV: u32 = 1 << 3;

/// The descriptor's flags: the firmware reads the buffer, there is a buffer,
/// and no interrupt is wanted.
pub(super) const FLAG_READ: u16 = 1 << 10;
const FLAG_BUFFER: u16 = 1 << 12;
const FLAG_NO_INTERRUPT: u16 = 1 << 13;

/// The firmware's word that it is busy, and how a busy one is asked again.
const BUSY: u16 = 12;
const TRIES: usize = 3;
const AGAIN_US: u32 = 10_000;
/// How long an answer may take.
const ANSWER_US: u32 = 1_000_000;

/// A command.
#[derive(Clone, Copy)]
pub(super) struct Command {
    pub opcode: u16,
    pub flags: u16,
    /// The descriptor's last four words.
    pub params: [u32; 4],
}

/// Runs `command`, whose buffer of `bytes` bytes is `buffer` if `bytes` is
/// not 0, and takes the answer's in its place: whether the firmware did it.
pub(super) fn run(
    regs: &Mmio,
    command: Command,
    buffer: &mut [u32],
    bytes: u16,
    delay: &mut Delay<'_>,
) -> bool {
    for _ in 0..TRIES {
        match once(regs, command, buffer, bytes, delay) {
            Ok(()) => return true,
            Err(BUSY) => delay(AGAIN_US),
            Err(_) => return false,
        }
    }
    false
}

/// One try: an error is the firmware's code, or 0 for no answer.
fn once(
    regs: &Mmio,
    command: Command,
    buffer: &mut [u32],
    bytes: u16,
    delay: &mut Delay<'_>,
) -> Result<(), u16> {
    let hicr = regs.read32(HICR);
    if hicr & HICR_EN == 0 {
        return Err(0);
    }
    if hicr & HICR_C != 0 {
        return Err(BUSY);
    }
    let with_buffer = if bytes > 0 { FLAG_BUFFER } else { 0 };
    let flags = command.flags | FLAG_NO_INTERRUPT | with_buffer;
    if command.flags & FLAG_READ != 0 {
        for (n, &word) in buffer.iter().enumerate() {
            regs.write32(BUFFER + 4 * n, word);
        }
    }
    let [a, b, c, d] = command.params;
    let first = u32::from(flags) | (u32::from(command.opcode) << 16);
    for (n, word) in [first, u32::from(bytes), 0, 0, a, b, c, d].into_iter().enumerate() {
        regs.write32(DESCRIPTOR + 4 * n, word);
    }
    regs.write32(HICR, (regs.read32(HICR) | HICR_C) & !(HICR_SV | HICR_EV));
    let mut answered = |bit| {
        let done = || {
            let hicr = regs.read32(HICR);
            hicr & bit != 0 || hicr & HICR_C == 0
        };
        wait_for(delay, ANSWER_US, 100, done);
        regs.read32(HICR)
    };
    let mut hicr = answered(HICR_SV);
    if hicr & HICR_SV != 0 && hicr & HICR_C != 0 {
        hicr = answered(HICR_EV);
    }
    if hicr & HICR_C != 0 || hicr & (HICR_SV | HICR_EV) == 0 {
        return Err(0);
    }
    let at = if hicr & HICR_EV != 0 { LATE_DESCRIPTOR } else { DESCRIPTOR };
    if (regs.read32(at) >> 16) as u16 != command.opcode {
        return Err(0);
    }
    let code = (regs.read32(at + 4) >> 16) as u16;
    if code != 0 {
        return Err(code);
    }
    for (n, word) in buffer.iter_mut().enumerate() {
        *word = regs.read32(BUFFER + 4 * n);
    }
    Ok(())
}
