// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Intel's panel PWM (`intel_backlight`, Phase 22, ADR 1135): the
//! backlight controller of the south display PCH, in the integrated
//! graphics device's registers.
//!
//! On a laptop whose PCH is Sunrise Point, Kaby Point or Cannon Point
//! the firmware sets the PWM up and turns it on. [`find`] takes it when
//! it is on, and the panel then dims by the duty, the low 16 bits of
//! `BLC_PWM_PCH_CTL2`; the period, its high 16 bits, is the most. The
//! kernel never turns the PWM on or changes its period, which are a
//! graphics driver's. Only the page that holds the two registers is
//! mapped (`radix_backlight::pwm` has the registers and the PCHs).

use radix_backlight::pwm::{self, BLC_PWM_PCH_CTL1, BLC_PWM_PCH_CTL2, Pwm};
use radix_hal::Devices;
use radix_hw::Mmio;
use radix_hw::pci::command;

use crate::Arch;
use crate::fs::disk;

/// Intel's PCI vendor ID.
const INTEL: u16 = 0x8086;
/// The PCI class of a display controller, and of an ISA bridge, in a
/// function's class word (class, subclass and interface).
const CLASS_DISPLAY: u32 = 0x03;
const CLASS_ISA_BRIDGE: u32 = 0x0601;

/// The page of the registers: they are at the same offsets in it.
const PAGE: usize = 4096;
const PAGE_START: usize = BLC_PWM_PCH_CTL1 & !(PAGE - 1);
const CTL1: usize = BLC_PWM_PCH_CTL1 - PAGE_START;
const CTL2: usize = BLC_PWM_PCH_CTL2 - PAGE_START;

/// A panel PWM the firmware left on.
pub struct Panel {
    page: Mmio,
    max: u32,
}

/// Looks for the PWM: an Intel display controller on the first root bus
/// whose PCH is one of those that have it, with the PWM on. Called once,
/// after the PCI scan.
pub fn find() -> Option<Panel> {
    let (mut display, mut bridge) = (None, None);
    disk::pci_functions(|function| {
        if function.vendor != INTEL {
            return;
        }
        let integrated = function.address.segment == 0 && function.address.bus == 0;
        if function.class >> 16 == CLASS_DISPLAY && integrated && display.is_none() {
            display = Some(function.address);
        } else if function.class >> 8 == CLASS_ISA_BRIDGE && bridge.is_none() {
            bridge = Some(function.device);
        }
    });
    pwm::pch_family(bridge?)?;
    // The registers are in BAR 0, read without sizing it: the function is
    // in use.
    let graphics = crate::pcie::config(display?)?;
    if graphics.command() & command::MEMORY == 0 {
        return None;
    }
    let start = graphics.bar_address(0)?.checked_add(PAGE_START as u64)?;
    let page = <Arch as Devices>::map_device(start, PAGE)?;
    let found = Pwm::decode(page.read32(CTL1), page.read32(CTL2))?;
    Some(Panel { page, max: u32::from(found.max_brightness()) })
}

impl Panel {
    /// The most the duty is, the PWM's period when it was found.
    pub fn max_brightness(&self) -> u32 {
        self.max
    }

    /// The duty now; `None` if the PWM has been turned off since.
    pub fn brightness(&self) -> Option<u32> {
        let now = Pwm::decode(self.page.read32(CTL1), self.page.read32(CTL2))?;
        Some(u32::from(now.brightness()))
    }

    /// Sets the duty to `level`, keeping the period; false if the PWM is
    /// off or `level` is above the period.
    pub fn set_brightness(&self, level: u32) -> bool {
        let ctl2 = self.page.read32(CTL2);
        let Some(now) = Pwm::decode(self.page.read32(CTL1), ctl2) else { return false };
        let Some(changed) = now.ctl2_for(ctl2, level) else { return false };
        self.page.write32(CTL2, changed);
        true
    }
}
