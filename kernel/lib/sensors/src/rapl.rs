// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The energy a processor package has used, from its Running Average
//! Power Limit (RAPL) counters, as Linux's `intel_rapl` driver reads them
//! (ADR 0668).
//!
//! Intel's processors (SDM volume 3, 15.10) count in 32-bit registers of
//! the package that wrap: the package (611h), its cores (639h), its
//! graphics (641h), its memory (619h) and, on laptops, the whole platform
//! (64Dh). Their unit is in bits 12:8 of MSR_RAPL_POWER_UNIT (606h), as a
//! power of one half of a joule. AMD's processors, from family 17h on, count
//! the package in a register of their own (C001_029Bh), with the unit laid
//! out the same in C001_0299h, where CPUID leaf 8000_0007h's EDX bit 14 says
//! they are there. Intel's MSR_PKG_POWER_INFO (614h) gives the power the
//! package is rated for, its thermal design power; AMD has no register that
//! does.
//!
//! No CPUID bit tells of Intel's, so a register that cannot be read, and
//! a counter that reads 0, mean the processor has none, as Linux takes
//! them: a hypervisor may let the registers be read and never count.
//!
//! What a counter says is a measurement or the processor's own estimate, and
//! it wraps after most of an hour at 30 W: who works out power from it reads
//! it more often than that. The energy between two readings over a short
//! time says what the processor worked on, finely enough to give away keys
//! (PLATYPUS, CVE-2020-8694), so who may read it is the caller's to limit.

use crate::coretemp::Msrs;

/// Intel's MSR_RAPL_POWER_UNIT.
const UNITS: u32 = 0x606;
/// Intel's MSR_PKG_POWER_INFO.
const PACKAGE_POWER_INFO: u32 = 0x614;
/// AMD's RAPL power unit register.
const AMD_UNITS: u32 = 0xc001_0299;
/// AMD's package energy status.
const AMD_PACKAGE_ENERGY: u32 = 0xc001_029b;

/// CPUID leaf 8000_0007h, EDX: AMD's processor has the counters.
pub const AMD_LEAF7_RAPL: u32 = 1 << 14;

/// The family 6 models of the Silvermont and Airmont cores, small Atoms
/// whose 606h says the unit in microjoules, as a power of two, and not as
/// the other processors' part of a joule.
const MICROJOULES: [u32; 6] = [0x37, 0x4a, 0x4c, 0x4d, 0x5a, 0x5d];
/// The family 6 server models whose memory counts in units of 15.3
/// microjoules, 2^-16 J, whatever 606h says: Haswell, Broadwell,
/// Broadwell-D, Skylake, Knights Landing, Knights Mill, and Ice Lake with
/// Ice Lake-D.
const MEMORY_UNIT_16: [u32; 8] = [0x3f, 0x4f, 0x56, 0x55, 0x57, 0x85, 0x6a, 0x6c];
/// The family 6 server models whose platform counter is in whole joules:
/// Sapphire Rapids and Emerald Rapids.
const PLATFORM_JOULES: [u32; 2] = [0x8f, 0xcf];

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

impl Maker {
    /// Whether it is an Intel processor of family 6 and one of `models`.
    fn is_one_of(self, models: &[u32]) -> bool {
        matches!(self, Maker::Intel { family: 6, model } if models.contains(&model))
    }
}

/// What a counter counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Domain {
    /// The processor package.
    Package,
    /// Its cores.
    Cores,
    /// What else is in it: on most, the graphics.
    Uncore,
    /// The memory.
    Memory,
    /// The whole machine but its screen and disks.
    Platform,
}

/// How many domains there are.
const DOMAINS: usize = 5;

impl Domain {
    /// What a package may count besides the whole of itself, in the order
    /// Linux numbers them.
    pub const PARTS: [Domain; DOMAINS - 1] =
        [Domain::Cores, Domain::Uncore, Domain::Memory, Domain::Platform];

    /// The name that Linux gives the domain; the package's is followed by its
    /// number.
    pub fn name(self) -> &'static str {
        match self {
            Domain::Package => "package",
            Domain::Cores => "core",
            Domain::Uncore => "uncore",
            Domain::Memory => "dram",
            Domain::Platform => "psys",
        }
    }

    /// The register that counts it on a processor of `maker`, if one does.
    fn register(self, maker: Maker) -> Option<u32> {
        match (maker, self) {
            (Maker::Amd, Domain::Package) => Some(AMD_PACKAGE_ENERGY),
            (Maker::Amd, _) => None,
            (Maker::Intel { .. }, Domain::Package) => Some(0x611),
            (Maker::Intel { .. }, Domain::Cores) => Some(0x639),
            (Maker::Intel { .. }, Domain::Uncore) => Some(0x641),
            (Maker::Intel { .. }, Domain::Memory) => Some(0x619),
            (Maker::Intel { .. }, Domain::Platform) => Some(0x64d),
        }
    }
}

/// What one counter says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    /// The energy counted since the counter last wrapped, in millionths of
    /// a joule.
    pub energy_uj: u64,
    /// The most the counter holds before it wraps to 0.
    pub range_uj: u64,
}

/// The unit a counter counts in.
#[derive(Clone, Copy, Debug)]
enum Unit {
    /// 2^-n joules.
    Joules(u32),
    /// 2^n microjoules.
    Microjoules(u32),
}

impl Unit {
    /// `count` of them, in millionths of a joule. A count is 32 bits, and n
    /// at most 31, so neither way overflows.
    fn microjoules(self, count: u32) -> u64 {
        match self {
            Unit::Joules(n) => millionths(count, n),
            Unit::Microjoules(n) => u64::from(count) << n,
        }
    }
}

/// `count` in units of 1/2^`shift`, in millionths. A count is 32 bits, so
/// a million times it fits.
fn millionths(count: u32, shift: u32) -> u64 {
    (u64::from(count) * 1_000_000) >> shift
}

/// What a package's counters say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reading {
    counts: [Option<Count>; DOMAINS],
    /// The power the package is rated for, in millionths of a watt, where
    /// it says.
    pub rated_uw: Option<u64>,
}

impl Reading {
    /// What the counter of `domain` says; `None` if the package has none.
    pub fn of(&self, domain: Domain) -> Option<Count> {
        self.counts[domain as usize]
    }

    /// This reading, with what `last` said of a counter that this one found
    /// at 0, as one is the moment it wraps.
    pub fn after(mut self, last: Option<Reading>) -> Reading {
        if let Some(last) = last {
            for (count, before) in self.counts.iter_mut().zip(last.counts) {
                *count = count.or(before);
            }
        }
        self
    }
}

/// What the running CPU's package has counted, on a processor of `maker`;
/// `None` if it has no counter of itself.
pub fn read(maker: Maker, msrs: &mut dyn Msrs) -> Option<Reading> {
    let units = msrs.read(if maker == Maker::Amd { AMD_UNITS } else { UNITS })? as u32;
    // A hypervisor's answer, where a processor always gives a unit.
    if units == 0 {
        return None;
    }
    // Bits 12:8 scale the energy, bits 3:0 the power.
    let (energy_shift, power_shift) = ((units >> 8) & 0x1f, units & 0xf);
    let atom = maker.is_one_of(&MICROJOULES);
    let unit = if atom { Unit::Microjoules(energy_shift) } else { Unit::Joules(energy_shift) };
    let mut count = |domain: Domain| {
        let unit = match domain {
            Domain::Memory if maker.is_one_of(&MEMORY_UNIT_16) => Unit::Joules(16),
            Domain::Platform if maker.is_one_of(&PLATFORM_JOULES) => Unit::Joules(0),
            _ => unit,
        };
        // The high half of a counter's register is reserved.
        let count = msrs.read(domain.register(maker)?)? as u32;
        (count != 0).then(|| Count {
            energy_uj: unit.microjoules(count),
            range_uj: unit.microjoules(u32::MAX),
        })
    };
    let mut counts = [None; DOMAINS];
    counts[Domain::Package as usize] = Some(count(Domain::Package)?);
    for domain in Domain::PARTS {
        counts[domain as usize] = count(domain);
    }
    // The small Atoms' unit of power is of another scale too.
    let rated = match maker {
        Maker::Intel { .. } if !atom => msrs.read(PACKAGE_POWER_INFO),
        _ => None,
    };
    let rated = rated.map(|info| (info & 0x7fff) as u32).filter(|&power| power != 0);
    Some(Reading { counts, rated_uw: rated.map(|power| millionths(power, power_shift)) })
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

    /// What `maker`'s processor says with these registers.
    fn read_of(maker: Maker, registers: &[(u32, u64)]) -> Option<Reading> {
        read(maker, &mut Registers(registers.iter().copied().collect()))
    }

    /// The energy `reading` has of `domain`, in millionths of a joule.
    fn energy(reading: Reading, domain: Domain) -> Option<u64> {
        reading.of(domain).map(|count| count.energy_uj)
    }

    const PACKAGE: u32 = 0x611;
    const CORES: u32 = 0x639;
    const UNCORE: u32 = 0x641;
    const MEMORY: u32 = 0x619;
    const PLATFORM: u32 = 0x64d;

    const XEON: Maker = Maker::Intel { family: 6, model: 0x55 };
    const LAPTOP: Maker = Maker::Intel { family: 6, model: 0x8e };
    /// 1/8 W, 1/2^14 J, and a time unit this does not read.
    const COMMON_UNITS: u64 = 0xa_0e03;

    #[test]
    fn a_xeon_counts_in_61_microjoules_and_says_its_rated_power() {
        let reading = read_of(
            XEON,
            &[
                (UNITS, COMMON_UNITS),
                // The high half is reserved, and is not part of the count.
                (PACKAGE, 0xdead_0000_0001_0000),
                // The memory's unit is 2^-16 J on this one, whatever 606h says.
                (MEMORY, 0x1_0000),
                // 1120 eighths of a watt, with the limits' fields above it.
                (PACKAGE_POWER_INFO, 0x0060_0898_0000_0460 | 1 << 16),
            ],
        )
        .unwrap();
        let package = reading.of(Domain::Package).unwrap();
        // 65,536 units of 1/16384 J are 4 J.
        assert_eq!(package, Count { energy_uj: 4_000_000, range_uj: 262_143_999_938 });
        assert_eq!(energy(reading, Domain::Memory), Some(1_000_000));
        assert_eq!(reading.rated_uw, Some(140_000_000));
    }

    #[test]
    fn a_laptop_counts_its_cores_and_graphics_too() {
        // No memory counter, and one for the platform that stays at 0.
        let reading = read_of(
            LAPTOP,
            &[
                (UNITS, COMMON_UNITS),
                (PACKAGE, 0x4000),
                (CORES, 0x2000),
                (UNCORE, 1),
                (PLATFORM, 0),
            ],
        )
        .unwrap();
        assert_eq!(energy(reading, Domain::Package), Some(1_000_000));
        assert_eq!(energy(reading, Domain::Cores), Some(500_000));
        assert_eq!(energy(reading, Domain::Uncore), Some(61));
        assert_eq!(energy(reading, Domain::Memory), None);
        assert_eq!(energy(reading, Domain::Platform), None);
    }

    #[test]
    fn a_newer_servers_platform_counts_in_joules() {
        let maker = Maker::Intel { family: 6, model: 0x8f };
        let reading =
            read_of(maker, &[(UNITS, COMMON_UNITS), (PACKAGE, 0x4000), (PLATFORM, 7)]).unwrap();
        assert_eq!(energy(reading, Domain::Package), Some(1_000_000));
        assert_eq!(energy(reading, Domain::Platform), Some(7_000_000));
    }

    #[test]
    fn a_small_atom_says_its_unit_in_microjoules() {
        // Units of 2^5 microjoules, and of power that are not read.
        let maker = Maker::Intel { family: 6, model: 0x37 };
        let registers = [(UNITS, 0x505), (PACKAGE, 0x7a12), (PACKAGE_POWER_INFO, 0x460)];
        let reading = read_of(maker, &registers).unwrap();
        let count = Count { energy_uj: 1_000_000, range_uj: 0xffff_ffff * 32 };
        assert_eq!(reading.of(Domain::Package), Some(count));
        assert_eq!(reading.rated_uw, None);
    }

    #[test]
    fn an_amd_processor_counts_in_registers_of_its_own_and_says_no_rated_power() {
        let registers = [(AMD_UNITS, 0xa1003), (AMD_PACKAGE_ENERGY, 0x2_0000), (CORES, 1)];
        let reading = read_of(Maker::Amd, &registers).unwrap();
        assert_eq!(energy(reading, Domain::Package), Some(2_000_000));
        assert_eq!(energy(reading, Domain::Cores), None);
        assert_eq!(reading.rated_uw, None);
        // Intel's registers are not there.
        assert_eq!(read_of(XEON, &registers), None);
    }

    #[test]
    fn a_register_that_faults_or_never_counts_is_no_counter() {
        assert_eq!(read_of(XEON, &[]), None);
        // A hypervisor's: they read, as 0.
        assert_eq!(read_of(XEON, &[(UNITS, COMMON_UNITS), (PACKAGE, 0)]), None);
        assert_eq!(read_of(XEON, &[(UNITS, 0), (PACKAGE, 7)]), None);
    }

    #[test]
    fn a_rated_power_of_nothing_is_none() {
        let registers = [(UNITS, COMMON_UNITS), (PACKAGE, 1), (PACKAGE_POWER_INFO, 0)];
        assert_eq!(read_of(XEON, &registers[..2]).unwrap().rated_uw, None);
        assert_eq!(read_of(XEON, &registers).unwrap().rated_uw, None);
    }

    #[test]
    fn a_counter_that_just_wrapped_keeps_what_it_said() {
        let said = |cores| [(UNITS, COMMON_UNITS), (PACKAGE, 0x4000), (CORES, cores)];
        let last = read_of(LAPTOP, &said(0x2000));
        let next = read_of(LAPTOP, &said(0)).unwrap();
        assert_eq!(energy(next, Domain::Cores), None);
        assert_eq!(energy(next.after(last), Domain::Cores), Some(500_000));
        assert_eq!(next.after(None), next);
    }
}
