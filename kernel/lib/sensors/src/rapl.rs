// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The energy a processor package has used, from its Running Average
//! Power Limit (RAPL) counters, as Linux's `intel_rapl` driver reads them
//! (ADR 0668).
//!
//! A package counts the energy it uses in a 32-bit register that wraps,
//! in units a second register gives: MSR_PKG_ENERGY_STATUS (611h) and
//! MSR_RAPL_POWER_UNIT (606h) on Intel's processors, and on AMD's, from
//! family 17h on, their own (C001_029Bh and C001_0299h, in the same
//! layout), where CPUID leaf 8000_0007h's EDX bit 14 says they are there.
//! Intel's MSR_PKG_POWER_INFO (614h) gives the power the package is rated
//! for, its thermal design power; AMD has no register that does.
//!
//! No CPUID bit tells of Intel's, so a register that cannot be read, and
//! a counter that reads 0, mean the processor has none, as Linux takes
//! them: a hypervisor may let the registers be read and never count.
//! Intel's first Atom processors with the counters (Silvermont and
//! Airmont) count in units of another scale, and are left out.
//!
//! The energy between two readings over a short time says what the
//! processor worked on, finely enough to give away keys (PLATYPUS,
//! CVE-2020-8694), so who may read it is the caller's to limit.

use crate::coretemp::Msrs;

/// Intel's MSR_RAPL_POWER_UNIT.
const UNITS: u32 = 0x606;
/// Intel's MSR_PKG_ENERGY_STATUS.
const PACKAGE_ENERGY: u32 = 0x611;
/// Intel's MSR_PKG_POWER_INFO.
const PACKAGE_POWER_INFO: u32 = 0x614;
/// AMD's RAPL power unit register.
const AMD_UNITS: u32 = 0xc001_0299;
/// AMD's package energy status.
const AMD_PACKAGE_ENERGY: u32 = 0xc001_029b;

/// CPUID leaf 8000_0007h, EDX: AMD's processor has the counters.
pub const AMD_LEAF7_RAPL: u32 = 1 << 14;

/// The family 6 models whose units are of another scale: Silvermont's
/// and Airmont's.
const OTHER_SCALE: [u32; 6] = [0x37, 0x4a, 0x4c, 0x4d, 0x5a, 0x5d];

/// Whose processor it is, which says which registers count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Maker {
    /// Intel's, of this family and model.
    Intel {
        /// The family CPUID gives, with its extension added.
        family: u32,
        /// The model, with its extension.
        model: u32,
    },
    /// AMD's, or Hygon's, where CPUID says it counts
    /// ([`AMD_LEAF7_RAPL`]).
    Amd,
}

/// What a package's counter says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    /// The energy counted since the counter last wrapped, in millionths of
    /// a joule.
    pub energy_uj: u64,
    /// The most the counter holds before it wraps to 0.
    pub range_uj: u64,
    /// The power the package is rated for, in millionths of a watt, where
    /// it says.
    pub rated_uw: Option<u64>,
}

/// `count` in units of 1/2^`shift`, in millionths. A count is 32 bits, so
/// a million times it fits.
fn millionths(count: u32, shift: u32) -> u64 {
    (u64::from(count) * 1_000_000) >> shift
}

/// What the running CPU's package has counted, on a processor of `maker`;
/// `None` if it has no counter.
pub fn read(maker: Maker, msrs: &mut dyn Msrs) -> Option<Reading> {
    let (units, energy) = match maker {
        Maker::Intel { family: 6, model } if OTHER_SCALE.contains(&model) => return None,
        Maker::Intel { .. } => (UNITS, PACKAGE_ENERGY),
        Maker::Amd => (AMD_UNITS, AMD_PACKAGE_ENERGY),
    };
    let units = msrs.read(units)? as u32;
    // Bits 12:8 scale the energy, bits 3:0 the power.
    let (energy_shift, power_shift) = ((units >> 8) & 0x1f, units & 0xf);
    let count = msrs.read(energy)? as u32;
    if units == 0 || count == 0 {
        return None;
    }
    let rated = match maker {
        Maker::Intel { .. } => msrs.read(PACKAGE_POWER_INFO).map(|info| (info & 0x7fff) as u32),
        Maker::Amd => None,
    };
    Some(Reading {
        energy_uj: millionths(count, energy_shift),
        range_uj: millionths(u32::MAX, energy_shift),
        rated_uw: rated.filter(|&power| power != 0).map(|power| millionths(power, power_shift)),
    })
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::collections::HashMap;

    use super::*;

    struct Registers(HashMap<u32, u64>);

    impl Msrs for Registers {
        fn read(&mut self, msr: u32) -> Option<u64> {
            self.0.get(&msr).copied()
        }
    }

    const XEON: Maker = Maker::Intel { family: 6, model: 0x55 };
    /// A Xeon's units: 1/8 W, 1/2^14 J, and a time unit this does not read.
    const XEON_UNITS: u64 = 0xa_0e03;

    #[test]
    fn a_xeon_counts_in_61_microjoules_and_says_its_rated_power() {
        let mut msrs = Registers(HashMap::from([
            (UNITS, XEON_UNITS),
            // The high half is reserved, and is not part of the count.
            (PACKAGE_ENERGY, 0xdead_0000_0001_0000),
            // 1120 eighths of a watt, with the limits' fields above it.
            (PACKAGE_POWER_INFO, 0x0060_0898_0000_0460 | 1 << 16),
        ]));
        let reading = read(XEON, &mut msrs).unwrap();
        // 65,536 units of 1/16384 J are 4 J.
        assert_eq!(reading.energy_uj, 4_000_000);
        assert_eq!(reading.range_uj, 262_143_999_938);
        assert_eq!(reading.rated_uw, Some(140_000_000));
    }

    #[test]
    fn an_amd_processor_counts_in_registers_of_its_own_and_says_no_rated_power() {
        let mut msrs =
            Registers(HashMap::from([(AMD_UNITS, 0xa1003), (AMD_PACKAGE_ENERGY, 0x2_0000)]));
        let reading = read(Maker::Amd, &mut msrs).unwrap();
        assert_eq!(reading.energy_uj, 2_000_000);
        assert_eq!(reading.rated_uw, None);
        // Intel's registers are not there.
        assert_eq!(read(XEON, &mut msrs), None);
    }

    #[test]
    fn a_register_that_faults_or_never_counts_is_no_counter() {
        assert_eq!(read(XEON, &mut Registers(HashMap::new())), None);
        // A hypervisor's: they read, as 0.
        let still = HashMap::from([(UNITS, XEON_UNITS), (PACKAGE_ENERGY, 0)]);
        assert_eq!(read(XEON, &mut Registers(still)), None);
        let unitless = HashMap::from([(UNITS, 0), (PACKAGE_ENERGY, 7)]);
        assert_eq!(read(XEON, &mut Registers(unitless)), None);
    }

    #[test]
    fn a_rated_power_of_nothing_is_none() {
        let msrs = HashMap::from([(UNITS, XEON_UNITS), (PACKAGE_ENERGY, 1)]);
        assert_eq!(read(XEON, &mut Registers(msrs)).unwrap().rated_uw, None);
        let zero =
            HashMap::from([(UNITS, XEON_UNITS), (PACKAGE_ENERGY, 1), (PACKAGE_POWER_INFO, 0)]);
        assert_eq!(read(XEON, &mut Registers(zero)).unwrap().rated_uw, None);
    }

    #[test]
    fn the_first_atoms_are_left_out() {
        let mut msrs = Registers(HashMap::from([(UNITS, XEON_UNITS), (PACKAGE_ENERGY, 0x1_0000)]));
        assert_eq!(read(Maker::Intel { family: 6, model: 0x37 }, &mut msrs), None);
        assert!(read(Maker::Intel { family: 6, model: 0x5c }, &mut msrs).is_some());
    }
}
