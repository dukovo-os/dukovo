// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The X550EM's internal PHY, between the MAC and the backplane, the cage or
//! the external PHY: its registers are reached through a sideband (IOSF),
//! and say which speeds it negotiates or is held to (FreeBSD's
//! `ixgbe_setup_kr_speed_x550em` and its neighbors).

use radix_hw::Mmio;
use radix_nic::{Delay, wait_for};

use super::sync::{PHY_SEMAPHORES, Semaphores};

const IOSF_CTRL: usize = 0x1_1144;
const IOSF_DATA: usize = 0x1_1148;
const IOSF_BUSY: u32 = 1 << 31;
const IOSF_FAILED: u32 = 0x3 << 18;
const IOSF_US: u32 = 1_000;

/// The KR PHY's registers of port 0; port 1's are 0x4000 further.
const LINK_CTRL_1: u32 = 0x420c;
const FLX_MASK_ST20: u32 = 0x5054;
const SGMII_CTRL: u32 = 0x42a0;
const RX_TRN_LINKUP_CTRL: u32 = 0x4b00;
const DSP_TXFFE_STATE_4: u32 = 0x4634;
const DSP_TXFFE_STATE_5: u32 = 0x4638;
const TX_COEFF_CTRL_1: u32 = 0x5520;
const PORT_STEP: u32 = 0x4000;

/// LINK_CTRL_1: the forced speed, SGMII, clause 37, what is advertised, and
/// negotiation and its restart.
const FORCE_SPEED: u32 = 0x7 << 8;
const FORCE_1G: u32 = 0x2 << 8;
const FORCE_10G: u32 = 0x4 << 8;
const SGMII: u32 = 1 << 12;
const CLAUSE_37: u32 = 1 << 13;
const CAP_KX: u32 = 1 << 16;
const CAP_KR: u32 = 1 << 18;
const AN_ENABLE: u32 = 1 << 29;
const AN_RESTART: u32 = 1 << 31;
/// FLX_MASK_ST20, the X553's: the SFI module's kind, the mode, the speed,
/// and the firmware's restart.
const ST20_SFI: u32 = 0x3 << 20;
const ST20_SFI_OPTICS: u32 = 1 << 20;
const ST20_SGMII: u32 = 1 << 25;
const ST20_AN37: u32 = 1 << 26;
const ST20_AN: u32 = 1 << 27;
const ST20_SPEED: u32 = 0x7 << 28;
const ST20_1G: u32 = 0x2 << 28;
const ST20_10G: u32 = 0x3 << 28;
const ST20_NEGOTIATED: u32 = 0x4 << 28;
const ST20_FW_RESTART: u32 = 1 << 31;
/// SGMII_CTRL's bits that hold the MAC at 100 or 10 Mb/s.
const HOLD_100: u32 = 1 << 12;
const HOLD_10: u32 = 1 << 19;
/// What iXFI, the X552's link to an X557, turns on and off besides.
const WITHOUT_PROTOCOL: u32 = 1 << 4;
const TXFFE_EN: u32 = (1 << 6) | (1 << 15) | (1 << 16);
const TX_OVERRIDE: u32 = (1 << 31) | (1 << 3) | (1 << 2) | (1 << 1);

/// A port's internal PHY.
#[derive(Clone, Copy)]
pub(super) struct Kr {
    pub semaphores: Semaphores,
    pub port: usize,
    /// Whether it is the X553's, which has FLX_MASK_ST20 too.
    pub x553: bool,
}

/// Its registers could not be reached.
#[derive(Debug)]
pub(super) struct Unreached;

impl Kr {
    /// Changes `register`: `clear` off, then `set` on.
    fn change(
        self,
        regs: &Mmio,
        register: u32,
        clear: u32,
        set: u32,
        delay: &mut Delay<'_>,
    ) -> Result<(), Unreached> {
        // Both PHYs': the sideband is one for the two ports.
        let both = PHY_SEMAPHORES[0] | PHY_SEMAPHORES[1];
        if !self.semaphores.take(regs, both, delay) {
            return Err(Unreached);
        }
        let changed = self.change_held(regs, register, clear, set, delay);
        self.semaphores.give(regs, both, delay);
        changed
    }

    fn change_held(
        self,
        regs: &Mmio,
        register: u32,
        clear: u32,
        set: u32,
        delay: &mut Delay<'_>,
    ) -> Result<(), Unreached> {
        let command = register + PORT_STEP * self.port as u32;
        let wait = |delay: &mut Delay<'_>| {
            if !wait_for(delay, IOSF_US, 10, || regs.read32(IOSF_CTRL) & IOSF_BUSY == 0)
                || regs.read32(IOSF_CTRL) & IOSF_FAILED != 0
            {
                return Err(Unreached);
            }
            Ok(())
        };
        regs.write32(IOSF_CTRL, command);
        wait(delay)?;
        let value = regs.read32(IOSF_DATA);
        regs.write32(IOSF_CTRL, command);
        regs.write32(IOSF_DATA, (value & !clear) | set);
        wait(delay)
    }

    /// Restarts negotiation, which also takes a forced speed up.
    fn restart(self, regs: &Mmio, delay: &mut Delay<'_>) -> Result<(), Unreached> {
        self.change(regs, LINK_CTRL_1, 0, AN_RESTART, delay)?;
        if self.x553 {
            self.change(regs, FLX_MASK_ST20, 0, ST20_FW_RESTART, delay)?;
        }
        Ok(())
    }

    /// Negotiates a backplane's link, advertising the speeds asked.
    pub fn negotiate(
        self,
        regs: &Mmio,
        ten: bool,
        one: bool,
        delay: &mut Delay<'_>,
    ) -> Result<(), Unreached> {
        let cap = if ten { CAP_KR } else { 0 } | if one { CAP_KX } else { 0 };
        self.change(regs, LINK_CTRL_1, CAP_KR | CAP_KX, AN_ENABLE | cap, delay)?;
        if self.x553 {
            let clear = ST20_SPEED | ST20_AN37 | ST20_SGMII;
            self.change(regs, FLX_MASK_ST20, clear, ST20_NEGOTIATED | ST20_AN, delay)?;
        }
        self.restart(regs, delay)
    }

    /// SGMII to a PHY that is not the firmware's: 1 Gb/s, and the MAC held
    /// to what the PHY is.
    pub fn sgmii(self, regs: &Mmio, delay: &mut Delay<'_>) -> Result<(), Unreached> {
        let clear = AN_ENABLE | FORCE_SPEED;
        self.change(regs, LINK_CTRL_1, clear, SGMII | CLAUSE_37 | FORCE_1G, delay)?;
        self.change(regs, SGMII_CTRL, 0, HOLD_10 | HOLD_100, delay)?;
        let clear = ST20_SPEED | ST20_AN;
        self.change(regs, FLX_MASK_ST20, clear, ST20_1G | ST20_SGMII | ST20_AN37, delay)?;
        self.restart(regs, delay)
    }

    /// SGMII to the firmware's PHY, whose speed the MAC learns by clause 37.
    pub fn sgmii_negotiated(self, regs: &Mmio, delay: &mut Delay<'_>) -> Result<(), Unreached> {
        self.change(regs, LINK_CTRL_1, AN_ENABLE | FORCE_SPEED, SGMII | CLAUSE_37, delay)?;
        self.change(regs, SGMII_CTRL, HOLD_10 | HOLD_100, 0, delay)?;
        let clear = ST20_SPEED | ST20_AN;
        self.change(regs, FLX_MASK_ST20, clear, ST20_NEGOTIATED | ST20_SGMII | ST20_AN37, delay)?;
        self.restart(regs, delay)
    }

    /// SFI straight to an X553's cage, at 10 or 1 Gb/s, for a passive cable
    /// (`linear`) or for optics.
    pub fn sfi(
        self,
        regs: &Mmio,
        ten: bool,
        linear: bool,
        delay: &mut Delay<'_>,
    ) -> Result<(), Unreached> {
        let kind = if linear { 0 } else { ST20_SFI_OPTICS };
        let speed = if ten { ST20_10G } else { ST20_1G };
        let clear = ST20_SFI | ST20_AN | ST20_AN37 | ST20_SGMII | ST20_SPEED;
        self.change(regs, FLX_MASK_ST20, clear, kind | speed, delay)?;
        self.restart(regs, delay)
    }

    /// iXFI, an X552's forced link to an X557 at the speed its copper has.
    pub fn ixfi(self, regs: &Mmio, ten: bool, delay: &mut Delay<'_>) -> Result<(), Unreached> {
        let speed = if ten { FORCE_10G } else { FORCE_1G };
        self.change(regs, LINK_CTRL_1, AN_ENABLE | FORCE_SPEED, speed, delay)?;
        self.change(regs, RX_TRN_LINKUP_CTRL, 0, WITHOUT_PROTOCOL, delay)?;
        self.change(regs, DSP_TXFFE_STATE_4, TXFFE_EN, 0, delay)?;
        self.change(regs, DSP_TXFFE_STATE_5, TXFFE_EN, 0, delay)?;
        self.change(regs, TX_COEFF_CTRL_1, 0, TX_OVERRIDE, delay)?;
        self.restart(regs, delay)
    }
}
