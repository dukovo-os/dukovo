// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Intel's panel PWM: the two registers of the south display PCH's
//! backlight controller (Sunrise Point, Kaby Point and Cannon Point), and
//! the PCHs that have it.
//!
//! The registers are in the graphics device's register space (its BAR
//! 0). The firmware sets the PWM up and turns it on; the kernel only
//! reads the period and changes the duty, as it never turns the PWM on or
//! changes its frequency, which are a graphics driver's.

/// `BLC_PWM_PCH_CTL1`'s offset in the graphics device's register space.
pub const BLC_PWM_PCH_CTL1: usize = 0xC8250;
/// `BLC_PWM_PCH_CTL2`'s offset.
pub const BLC_PWM_PCH_CTL2: usize = 0xC8254;

/// `BLC_PWM_PCH_CTL1` bit 31: the PWM is on.
pub const CTL1_ENABLE: u32 = 1 << 31;
/// `BLC_PWM_PCH_CTL2` bits 31:16: the PWM's period, in the controller's
/// clock ticks.
const PERIOD_SHIFT: u32 = 16;
/// `BLC_PWM_PCH_CTL2` bits 15:0: how many of those ticks the backlight is
/// on.
const DUTY_MASK: u32 = 0xFFFF;

/// The PCH families whose controller has these registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pch {
    /// The 100 Series, Sunrise Point.
    SunrisePoint,
    /// The 200 Series, Kaby Point.
    KabyPoint,
    /// The 300 Series, Cannon Point.
    CannonPoint,
}

/// The family of the PCH whose ISA bridge (its LPC or eSPI controller) has
/// PCI device ID `device`, if its backlight controller is the one here.
///
/// The families are told apart by the ID's top nine bits, as Linux's
/// `intel_pch` driver does (it masks with 0xFF80): Sunrise Point-LP
/// 0x9D00 to 0x9D7F, Sunrise Point-H 0xA100 to 0xA17F, Kaby Point
/// 0xA280 to 0xA2FF, Cannon Point-LP 0x9D80 to 0x9DFF and Cannon Point-H
/// 0xA300 to 0xA37F.
pub fn pch_family(device: u16) -> Option<Pch> {
    match device & 0xFF80 {
        0x9D00 | 0xA100 => Some(Pch::SunrisePoint),
        0xA280 => Some(Pch::KabyPoint),
        0x9D80 | 0xA300 => Some(Pch::CannonPoint),
        _ => None,
    }
}

impl Pch {
    /// The family's name, as Intel's datasheets give it.
    pub fn name(self) -> &'static str {
        match self {
            Pch::SunrisePoint => "Sunrise Point",
            Pch::KabyPoint => "Kaby Point",
            Pch::CannonPoint => "Cannon Point",
        }
    }
}

/// What the two registers say of a PWM the firmware left on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pwm {
    period: u16,
    duty: u16,
}

impl Pwm {
    /// The PWM `ctl1` and `ctl2` describe: `None` when the firmware left
    /// it off (`ctl1` bit 31 clear) or with no period, which a graphics
    /// driver has yet to set up.
    pub fn decode(ctl1: u32, ctl2: u32) -> Option<Pwm> {
        if ctl1 & CTL1_ENABLE == 0 {
            return None;
        }
        let period = u16::try_from(ctl2 >> PERIOD_SHIFT).ok()?;
        if period == 0 {
            return None;
        }
        Some(Pwm { period, duty: (ctl2 & DUTY_MASK) as u16 })
    }

    /// The most the duty can be: the period.
    pub fn max_brightness(self) -> u16 {
        self.period
    }

    /// How many ticks of the period the backlight is on.
    pub fn brightness(self) -> u16 {
        self.duty
    }

    /// `ctl2` with the duty `level` and the period kept; `None` for a
    /// level above the period.
    pub fn ctl2_for(self, ctl2: u32, level: u32) -> Option<u32> {
        if level > u32::from(self.period) {
            return None;
        }
        Some((ctl2 & !DUTY_MASK) | level)
    }
}
