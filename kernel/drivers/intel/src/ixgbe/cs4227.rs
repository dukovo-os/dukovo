// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The CS4227 retimer between an X552 and its two cages, on the wires the
//! modules are on: a multiplexer picks the port's (FreeBSD's
//! `ixgbe_check_cs4227`). The X553's SFP+ boards have it, or the four-port
//! CS4223, on MDIO.

use radix_hw::Mmio;
use radix_nic::Delay;

use super::i2c::{Bus, Silent};
use super::mdio::{self, Mdio};
use super::wires::Wires;
use crate::shared;

/// Its address on the wires, and the port expander's that resets it.
const RETIMER: u8 = 0xbe;
const EXPANDER: u8 = 0x70;
/// The expander's registers and the bit that the reset line is on.
const OUTPUT: u8 = 1;
const CONFIGURE: u8 = 3;
const RESET_LINE: u8 = 1 << 1;

/// Registers: a scratch word that says which driver reset it, and whether
/// its firmware loaded.
const SCRATCH: u16 = 2;
const RESET_PENDING: u16 = 0x1357;
const RESET_COMPLETE: u16 = 0x5aa5;
const EFUSE_STATUS: u16 = 0x181;
const EEPROM_STATUS: u16 = 0x5001;
/// The line side's equalizer, a word for each 0x1000 of registers, its mode
/// for a passive cable or for optics.
const LINE_MODE: u16 = 0x12b0;
const COPPER: u16 = 2;
const OPTICS: u16 = 4;
/// What kind of retimer answers on MDIO, and the four-port one.
const SKU: u16 = 0x19f;
const FOUR_PORTS: u16 = 0x0010;

/// How long the reset takes.
const CHECKS: u32 = 15;
const CHECK_US: u32 = 30_000;
const PULSE_US: u32 = 500;
const BOOT_US: u32 = 450_000;

/// The one's complement of the one's complement sum of `bytes`.
fn checksum(bytes: &[u8]) -> u8 {
    let sum = bytes.iter().fold(0u16, |sum, &byte| {
        let sum = sum + u16::from(byte);
        (sum & 0xff) + (sum >> 8)
    });
    !(sum as u8)
}

fn read(bus: &mut Bus<'_, '_>, register: u16) -> Result<u16, Silent> {
    let [high, low] = register.to_be_bytes();
    let high = (high << 1) | 1;
    let mut answer = [0; 3];
    let sent = [RETIMER, high, low, checksum(&[high, low])];
    bus.transfer(&sent, RETIMER | 1, &mut answer)?;
    Ok(u16::from_be_bytes([answer[0], answer[1]]))
}

fn write(bus: &mut Bus<'_, '_>, register: u16, value: u16) -> Result<(), Silent> {
    let [high, low] = register.to_be_bytes();
    let high = (high << 1) & 0xfe;
    let [most, least] = value.to_be_bytes();
    let sum = checksum(&[high, low, most, least]);
    bus.transfer(&[RETIMER, high, low, most, least, sum], 0, &mut [])
}

/// Sets `bit` of the expander's `register`, or clears it.
fn expander(bus: &mut Bus<'_, '_>, register: u8, bit: u8, on: bool) -> Result<(), Silent> {
    let mut value = [0];
    bus.read(EXPANDER, register, &mut value)?;
    let value = if on { value[0] | bit } else { value[0] & !bit };
    bus.transfer(&[EXPANDER << 1, register, value], 0, &mut [])
}

/// Pulses its reset line and waits for its firmware to load.
fn reset(regs: &Mmio, wires: Wires, delay: &mut Delay<'_>) -> bool {
    let pulsed = wires.hold(regs, delay, |bus| {
        expander(bus, OUTPUT, RESET_LINE, true)?;
        expander(bus, CONFIGURE, RESET_LINE, false)?;
        expander(bus, OUTPUT, RESET_LINE, false)?;
        bus.wait(PULSE_US);
        expander(bus, OUTPUT, RESET_LINE, true)
    });
    if !matches!(pulsed, Some(Ok(()))) {
        return false;
    }
    delay(BOOT_US);
    for _ in 0..CHECKS {
        if let Some(Ok(1)) = wires.hold(regs, delay, |bus| read(bus, EFUSE_STATUS)) {
            break;
        }
        delay(CHECK_US);
    }
    matches!(wires.hold(regs, delay, |bus| read(bus, EEPROM_STATUS)), Some(Ok(status)) if status & 1 != 0)
}

/// Resets the retimer, if no driver of either port has since it was powered:
/// false if it does not come up.
pub(super) fn start(regs: &Mmio, wires: Wires, delay: &mut Delay<'_>) -> bool {
    for _ in 0..CHECKS {
        match wires.hold(regs, delay, |bus| read(bus, SCRATCH)) {
            Some(Ok(RESET_COMPLETE)) => return true,
            // The other port is at it.
            Some(Ok(RESET_PENDING)) => delay(CHECK_US),
            _ => break,
        }
    }
    if !reset(regs, wires, delay) {
        return false;
    }
    let _ = wires.hold(regs, delay, |bus| write(bus, SCRATCH, RESET_PENDING));
    delay(10_000);
    matches!(wires.hold(regs, delay, |bus| write(bus, SCRATCH, RESET_COMPLETE)), Some(Ok(())))
}

/// The equalizer's mode word.
fn line_mode(passive: bool) -> u16 {
    let mode = if passive { COPPER } else { OPTICS };
    (mode << 1) | 1
}

/// Sets the X552's retimer's line side for the module of `port`.
pub(super) fn set_line(
    regs: &Mmio,
    wires: Wires,
    port: usize,
    passive: bool,
    delay: &mut Delay<'_>,
) -> bool {
    let register = LINE_MODE + ((port as u16) << 12);
    let written = wires.hold(regs, delay, |bus| write(bus, register, line_mode(passive)));
    matches!(written, Some(Ok(())))
}

/// The same for an X553's retimer, on MDIO; `second` says the port is one of
/// the second pair, on a four-port one.
pub(super) fn set_line_mdio(
    regs: &Mmio,
    phy: Mdio,
    second: bool,
    passive: bool,
    delay: &mut Delay<'_>,
) -> bool {
    let Some(sku) = phy.read(regs, mdio::NONE, SKU, delay) else {
        return false;
    };
    let pair = if sku == FOUR_PORTS && second { 2 } else { 0 };
    let register = LINE_MODE + (((phy.port as u16) + pair) << 12);
    let Some(old) = phy.read(regs, mdio::NONE, register, delay) else {
        return false;
    };
    let value = (old & !((COPPER << 1) | (OPTICS << 1))) | line_mode(passive);
    phy.write(regs, mdio::NONE, register, value, delay)
}

/// Sets up the pins of an X552's multiplexer: SDP1 an output, low for port
/// 0's wires.
pub(super) fn multiplexer(regs: &Mmio, port: usize) {
    const ESDP: usize = 0x0_0020;
    const SDP0: u32 = 1 << 0;
    const SDP1: u32 = 1 << 1;
    const SDP0_OUT: u32 = 1 << 8;
    const SDP1_OUT: u32 = 1 << 9;
    const SDP0_NATIVE: u32 = 1 << 16;
    const SDP1_NATIVE: u32 = 1 << 17;
    if port == 1 {
        shared::update(regs, ESDP, SDP1_OUT, SDP1_NATIVE | SDP1);
    }
    shared::update(regs, ESDP, 0, SDP0_NATIVE | SDP0_OUT | SDP0);
}
