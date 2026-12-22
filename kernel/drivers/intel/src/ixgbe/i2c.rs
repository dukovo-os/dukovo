// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The two wires to a module's memory, which the card gives no controller
//! for: I2CCTL's bits are the wires, and the driver clocks them itself at
//! 100 kHz (the SFP+ MSA, SFF-8431). A module that needs time holds the
//! clock low, which is waited out.
//!
//! The wires are open drain: writing a 1 lets one go, and it reads 0 while
//! either end holds it down. Both ports of a card may have their wires under
//! the PHY's semaphore, which the caller holds.

use radix_hw::Mmio;
use radix_nic::Delay;

/// Where I2CCTL is, and its bits. A bit that a controller lacks is 0.
pub(super) struct Pins {
    pub register: usize,
    pub clock_in: u32,
    pub clock_out: u32,
    pub data_in: u32,
    pub data_out: u32,
}

/// The 82599's.
pub(super) static I2CCTL_82599: Pins = Pins {
    register: 0x0_0028,
    clock_in: 1 << 0,
    clock_out: 1 << 1,
    data_in: 1 << 2,
    data_out: 1 << 3,
};

/// Half a bit at 100 kHz.
const HALF_US: u32 = 5;
/// How long a module may hold the clock low: SFF-8431 has 500 us.
const STRETCH_US: u32 = 500;

/// Nothing acknowledged, or the clock never rose.
#[derive(Debug)]
pub(super) struct Silent;

/// The wires, during one transaction.
pub(super) struct Bus<'a, 'd> {
    regs: &'a Mmio,
    pins: &'static Pins,
    delay: &'a mut Delay<'d>,
    /// What I2CCTL was last written.
    wires: u32,
}

impl<'a, 'd> Bus<'a, 'd> {
    pub fn new(regs: &'a Mmio, pins: &'static Pins, delay: &'a mut Delay<'d>) -> Bus<'a, 'd> {
        let wires = regs.read32(pins.register) | pins.clock_out | pins.data_out;
        Bus { regs, pins, delay, wires }
    }

    /// Reads `out.len()` bytes from `offset` of the memory at the seven-bit
    /// address `device`.
    pub fn read(&mut self, device: u8, offset: u8, out: &mut [u8]) -> Result<(), Silent> {
        let read = self.try_read(device, offset, out);
        if read.is_err() {
            self.clear();
        }
        read
    }

    fn try_read(&mut self, device: u8, offset: u8, out: &mut [u8]) -> Result<(), Silent> {
        self.start()?;
        self.send(device << 1)?;
        self.send(offset)?;
        self.start()?;
        self.send((device << 1) | 1)?;
        let last = out.len().saturating_sub(1);
        for (n, byte) in out.iter_mut().enumerate() {
            *byte = 0;
            for _ in 0..8 {
                *byte = (*byte << 1) | u8::from(self.receive_bit()?);
            }
            // Every byte but the last is acknowledged, which asks for more.
            self.send_bit(n == last)?;
        }
        self.stop()
    }

    /// Lets go of a module that is in the middle of a byte: nine clocks
    /// with the data let go, then a stop.
    fn clear(&mut self) {
        for _ in 0..9 {
            // A clock that is stuck low is stuck for the stop too.
            if self.receive_bit().is_err() {
                break;
            }
        }
        let _ = self.stop();
    }

    fn start(&mut self) -> Result<(), Silent> {
        self.data(true);
        self.raise_clock()?;
        self.data(false);
        (self.delay)(HALF_US);
        self.lower_clock();
        Ok(())
    }

    fn stop(&mut self) -> Result<(), Silent> {
        self.data(false);
        self.raise_clock()?;
        self.data(true);
        (self.delay)(HALF_US);
        Ok(())
    }

    /// Sends a byte and looks for the other end's acknowledgment.
    fn send(&mut self, byte: u8) -> Result<(), Silent> {
        for bit in (0..8).rev() {
            self.send_bit(byte & (1 << bit) != 0)?;
        }
        if self.receive_bit()? { Err(Silent) } else { Ok(()) }
    }

    fn send_bit(&mut self, bit: bool) -> Result<(), Silent> {
        self.data(bit);
        self.raise_clock()?;
        self.lower_clock();
        Ok(())
    }

    fn receive_bit(&mut self) -> Result<bool, Silent> {
        self.data(true);
        self.raise_clock()?;
        let bit = self.regs.read32(self.pins.register) & self.pins.data_in != 0;
        self.lower_clock();
        Ok(bit)
    }

    fn data(&mut self, high: bool) {
        let bit = self.pins.data_out;
        self.wires = if high { self.wires | bit } else { self.wires & !bit };
        self.write();
    }

    /// Lets the clock go, waits for it to be high, and for half a bit.
    fn raise_clock(&mut self) -> Result<(), Silent> {
        self.wires |= self.pins.clock_out;
        self.write();
        for _ in 0..STRETCH_US {
            if self.regs.read32(self.pins.register) & self.pins.clock_in != 0 {
                (self.delay)(HALF_US);
                return Ok(());
            }
            (self.delay)(1);
        }
        Err(Silent)
    }

    fn lower_clock(&mut self) {
        self.wires &= !self.pins.clock_out;
        self.write();
        (self.delay)(HALF_US);
    }

    /// Writes the wires, and reads them back so that the write is at the
    /// card before time is counted.
    fn write(&mut self) {
        self.regs.write32(self.pins.register, self.wires);
        let _ = self.regs.read32(self.pins.register);
    }
}
