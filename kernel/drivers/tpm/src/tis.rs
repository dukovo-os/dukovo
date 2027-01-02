// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The FIFO interface (TIS 1.3, and the FIFO of the TCG PC Client Platform
//! TPM Profile, section 6): a command goes in and its answer comes out a
//! byte at a time through one register, as many at once as the burst count
//! says. The kernel uses locality 0.

use crate::{
    BUFFER_SIZE, COMMAND_TIMEOUT_US, Error, HEADER_SIZE, Registers, TIMEOUT_A_US, TIMEOUT_B_US,
    TIMEOUT_C_US, TIMEOUT_D_US, Transport, answer_size, wait_for,
};

/// Where locality 0's registers are on a PC.
pub const ADDRESS: u64 = 0xfed4_0000;
/// The bytes of a locality's registers.
pub const SIZE: usize = 0x1000;

pub(crate) const ACCESS: usize = 0x00;
pub(crate) const STS: usize = 0x18;
pub(crate) const DATA_FIFO: usize = 0x24;
pub(crate) const INTERFACE_ID: usize = 0x30;

pub(crate) const ACCESS_VALID: u8 = 0x80;
pub(crate) const ACCESS_ACTIVE_LOCALITY: u8 = 0x20;
pub(crate) const ACCESS_REQUEST_USE: u8 = 0x02;

pub(crate) const STS_VALID: u8 = 0x80;
pub(crate) const STS_COMMAND_READY: u8 = 0x40;
pub(crate) const STS_GO: u8 = 0x20;
pub(crate) const STS_DATA_AVAIL: u8 = 0x10;
pub(crate) const STS_EXPECT: u8 = 0x08;
pub(crate) const STS_RESPONSE_RETRY: u8 = 0x02;

/// Whether the registers at [`ADDRESS`] are a command response buffer's just
/// now: a chip of the profile says in `INTERFACE_ID` which it shows.
pub fn is_crb(registers: &impl Registers) -> bool {
    registers.read32(INTERFACE_ID) & 0xf == 1
}

/// A TPM behind the FIFO interface.
pub struct Tis<R> {
    registers: R,
}

impl<R: Registers> Tis<R> {
    /// The TPM whose locality 0 registers `registers` are.
    pub fn new(registers: R) -> Tis<R> {
        Tis { registers }
    }

    fn status(&self) -> u8 {
        self.registers.read8(STS)
    }

    /// The status once the chip says its bits are valid.
    fn valid_status(&self) -> Result<u8, Error> {
        let mut status = 0;
        wait_for(&self.registers, TIMEOUT_C_US, || {
            status = self.status();
            status != u8::MAX && status & STS_VALID != 0
        })?;
        Ok(status)
    }

    /// How many bytes the FIFO takes or gives now. It reads 0 while a
    /// discrete chip catches up.
    fn burst(&self) -> Result<usize, Error> {
        let mut count = 0;
        wait_for(&self.registers, TIMEOUT_D_US, || {
            count = (self.registers.read32(STS) >> 8) as u16;
            count != 0
        })?;
        Ok(usize::from(count))
    }

    fn request_locality(&self) -> Result<(), Error> {
        let mut access = 0;
        wait_for(&self.registers, TIMEOUT_A_US, || {
            access = self.registers.read8(ACCESS);
            access != u8::MAX && access & ACCESS_VALID != 0
        })
        .map_err(|_| Error::NoDevice)?;
        if access & ACCESS_ACTIVE_LOCALITY != 0 {
            return Ok(());
        }
        self.registers.write8(ACCESS, ACCESS_REQUEST_USE);
        wait_for(&self.registers, TIMEOUT_A_US, || {
            let held = ACCESS_VALID | ACCESS_ACTIVE_LOCALITY;
            self.registers.read8(ACCESS) & held == held
        })
    }

    /// Brings the chip to where it takes a command.
    fn ready(&self) -> Result<(), Error> {
        let ready = || self.status() & STS_COMMAND_READY != 0;
        if ready() {
            return Ok(());
        }
        self.registers.write8(STS, STS_COMMAND_READY);
        if wait_for(&self.registers, TIMEOUT_B_US, ready).is_ok() {
            return Ok(());
        }
        // A chip left with an answer goes idle at the first write and ready
        // only at a second.
        self.registers.write8(STS, STS_COMMAND_READY);
        wait_for(&self.registers, TIMEOUT_B_US, ready)
    }

    fn send(&self, command: &[u8]) -> Result<(), Error> {
        self.ready()?;
        // The last byte goes alone: the chip expects more until it has it.
        let (last, mut rest) = command.split_last().ok_or(Error::BadCommand)?;
        while !rest.is_empty() {
            let (now, later) = rest.split_at(self.burst()?.min(rest.len()));
            for &byte in now {
                self.registers.write8(DATA_FIFO, byte);
            }
            rest = later;
        }
        if self.valid_status()? & STS_EXPECT == 0 {
            return Err(Error::NotTaken);
        }
        self.burst()?;
        self.registers.write8(DATA_FIFO, *last);
        if self.valid_status()? & STS_EXPECT != 0 {
            return Err(Error::NotTaken);
        }
        Ok(())
    }

    fn read_bytes(&self, out: &mut [u8]) -> Result<(), Error> {
        let mut got = 0;
        while got < out.len() {
            if self.valid_status()? & STS_DATA_AVAIL == 0 {
                return Err(Error::ShortAnswer);
            }
            let now = self.burst()?.min(out.len() - got);
            for byte in &mut out[got..got + now] {
                *byte = self.registers.read8(DATA_FIFO);
            }
            got += now;
        }
        Ok(())
    }

    fn read_answer(&self, buffer: &mut [u8]) -> Result<usize, Error> {
        let (header, body) = buffer.split_at_mut(HEADER_SIZE);
        self.read_bytes(header)?;
        let size = answer_size(header, HEADER_SIZE + body.len())?;
        self.read_bytes(&mut body[..size - HEADER_SIZE])?;
        if self.valid_status()? & STS_DATA_AVAIL != 0 {
            return Err(Error::BadAnswer);
        }
        Ok(size)
    }

    fn exchange(&self, buffer: &mut [u8], len: usize) -> Result<usize, Error> {
        self.send(&buffer[..len])?;
        self.registers.write8(STS, STS_GO);
        wait_for(&self.registers, COMMAND_TIMEOUT_US, || {
            let status = self.status();
            let answered = STS_VALID | STS_DATA_AVAIL;
            status != u8::MAX && status & answered == answered
        })?;
        match self.read_answer(buffer) {
            // The chip gives the same answer again from its first byte.
            Err(Error::BadAnswer | Error::ShortAnswer) => {
                self.registers.write8(STS, STS_RESPONSE_RETRY);
                self.read_answer(buffer)
            }
            read => read,
        }
    }
}

impl<R: Registers> Transport for Tis<R> {
    fn transmit(&mut self, buffer: &mut [u8], len: usize) -> Result<usize, Error> {
        let room = buffer.len().min(BUFFER_SIZE);
        if !(HEADER_SIZE..=room).contains(&len) {
            return Err(Error::BadCommand);
        }
        self.request_locality()?;
        let answer = self.exchange(&mut buffer[..room], len);
        // Ends the command, or cancels one that still runs.
        self.registers.write8(STS, STS_COMMAND_READY);
        // Writing activeLocality gives the locality back.
        self.registers.write8(ACCESS, ACCESS_ACTIVE_LOCALITY);
        answer
    }
}
