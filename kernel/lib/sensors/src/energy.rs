// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The energy counters that processors keep of themselves, as Linux's
//! `powercap` class shows them (ADR 1186).
//!
//! Intel's (Running Average Power Limit, SDM volume 3, 15.10) are 32-bit
//! registers of the package that count up by a unit of energy, which
//! MSR_RAPL_POWER_UNIT (606h) gives in bits 12:8 as a power of one half of
//! a joule: the package (611h), its cores (639h), its graphics (641h), its
//! memory (619h) and, on laptops, the whole platform (64Dh). AMD's count the
//! package (C001029Bh), with the unit in C0010299h, on the processors that
//! say so in CPUID leaf 80000007h, EDX bit 14. A register that a processor
//! lacks faults or stays at 0.
//!
//! What a counter says is a measurement or the processor's own estimate, and
//! it comes back to 0 when it is full, which takes most of an hour at 30 W:
//! who works out power from it reads it more often than that.

use crate::coretemp::Msrs;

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
pub const DOMAINS: usize = 5;

impl Domain {
    /// Every domain, in the order [`Counts`] has them.
    pub const ALL: [Domain; DOMAINS] =
        [Domain::Package, Domain::Cores, Domain::Uncore, Domain::Memory, Domain::Platform];

    /// The name that Linux gives the domain's zone; the package's is followed
    /// by its number.
    pub fn name(self) -> &'static str {
        match self {
            Domain::Package => "package",
            Domain::Cores => "core",
            Domain::Uncore => "uncore",
            Domain::Memory => "dram",
            Domain::Platform => "psys",
        }
    }

    /// Intel's register of it.
    fn register(self) -> u32 {
        match self {
            Domain::Package => 0x611,
            Domain::Cores => 0x639,
            Domain::Uncore => 0x641,
            Domain::Memory => 0x619,
            Domain::Platform => 0x64d,
        }
    }
}

/// Which registers a processor has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Intel's, on a processor of this model of family 6.
    Intel {
        /// Its model.
        model: u32,
    },
    /// AMD's.
    Amd,
}

const INTEL_UNIT: u32 = 0x606;
const AMD_UNIT: u32 = 0xc001_0299;
const AMD_PACKAGE: u32 = 0xc001_029b;

/// The server processors whose memory counts in units of 15.3 microjoules,
/// 2^-16 J, whatever 606h says: Haswell, Broadwell, Broadwell-D, Skylake,
/// Knights Landing, Knights Mill, and Ice Lake with Ice Lake-D.
const MEMORY_UNIT_16: [u32; 8] = [0x3f, 0x4f, 0x56, 0x55, 0x57, 0x85, 0x6a, 0x6c];
/// The server processors whose platform counter is in whole joules:
/// Sapphire Rapids and Emerald Rapids.
const PLATFORM_JOULES: [u32; 2] = [0x8f, 0xcf];
/// The Atoms of the Silvermont and Airmont cores, whose 606h says the unit
/// in microjoules, as a power of two, and not the other processors' part of
/// a joule.
const MICROJOULES: [u32; 6] = [0x37, 0x4a, 0x4c, 0x4d, 0x5a, 0x5d];

/// What a processor's counters say, each in microjoules.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts([Option<Count>; DOMAINS]);

/// What one counter says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count {
    /// The energy used since it last was 0, in microjoules.
    pub microjoules: u64,
    /// Where it comes back to 0.
    pub range: u64,
}

/// The unit a counter counts in.
#[derive(Clone, Copy, Debug)]
enum Unit {
    /// 2^-n joules.
    Joules(u32),
    /// 2^n microjoules.
    Microjoules(u32),
}

impl Count {
    /// The count `raw` of a 32-bit counter in units of `unit`.
    fn of(raw: u64, unit: Unit) -> Count {
        let microjoules = |raw: u64| match unit {
            Unit::Joules(n) => (raw * 1_000_000) >> n,
            Unit::Microjoules(n) => raw << n,
        };
        Count { microjoules: microjoules(raw & 0xffff_ffff), range: microjoules(0xffff_ffff) }
    }
}

impl Counts {
    /// What the counter of `domain` says; `None` if the processor has none.
    pub fn of(&self, domain: Domain) -> Option<Count> {
        self.0[domain as usize]
    }

    /// Reads the counters of the package that the running CPU is in, a
    /// `kind`; `None` when it has none.
    pub fn read(kind: Kind, msrs: &mut dyn Msrs) -> Option<Counts> {
        let register = if kind == Kind::Amd { AMD_UNIT } else { INTEL_UNIT };
        let unit = match msrs.read(register)? {
            // A hypervisor's answer, where the processor always gives one.
            0 => return None,
            value => {
                let n = ((value >> 8) & 0x1f) as u32;
                match kind {
                    Kind::Intel { model } if MICROJOULES.contains(&model) => Unit::Microjoules(n),
                    _ => Unit::Joules(n),
                }
            }
        };
        let mut counts = Counts::default();
        for domain in Domain::ALL {
            let (register, unit) = match kind {
                Kind::Amd if domain == Domain::Package => (AMD_PACKAGE, unit),
                Kind::Amd => continue,
                Kind::Intel { model }
                    if domain == Domain::Memory && MEMORY_UNIT_16.contains(&model) =>
                {
                    (domain.register(), Unit::Joules(16))
                }
                Kind::Intel { model }
                    if domain == Domain::Platform && PLATFORM_JOULES.contains(&model) =>
                {
                    (domain.register(), Unit::Joules(0))
                }
                Kind::Intel { .. } => (domain.register(), unit),
            };
            counts.0[domain as usize] =
                msrs.read(register).filter(|&raw| raw != 0).map(|raw| Count::of(raw, unit));
        }
        counts.0.iter().any(Option::is_some).then_some(counts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A processor with these registers.
    struct Sim(&'static [(u32, u64)]);

    impl Msrs for Sim {
        fn read(&mut self, msr: u32) -> Option<u64> {
            self.0.iter().find(|&&(number, _)| number == msr).map(|&(_, value)| value)
        }
    }

    const LAPTOP: Kind = Kind::Intel { model: 0x8e };

    #[test]
    fn a_laptops_counters_are_in_microjoules() {
        // Units of 2^-14 J; no memory counter, and one for the platform that
        // stays at 0.
        let mut msrs = Sim(&[
            (0x606, 0x000a_0e03),
            (0x611, 0x0000_4000),
            (0x639, 0x0000_2000),
            (0x641, 0x1),
            (0x64d, 0),
        ]);
        let counts = Counts::read(LAPTOP, &mut msrs).unwrap();
        let package = counts.of(Domain::Package).unwrap();
        assert_eq!(package.microjoules, 1_000_000);
        assert_eq!(package.range, 262_143_999_938);
        assert_eq!(counts.of(Domain::Cores).unwrap().microjoules, 500_000);
        assert_eq!(counts.of(Domain::Uncore).unwrap().microjoules, 61);
        assert_eq!(counts.of(Domain::Memory), None);
        assert_eq!(counts.of(Domain::Platform), None);
    }

    #[test]
    fn a_servers_memory_has_a_unit_of_its_own() {
        let mut msrs = Sim(&[(0x606, 0x000a_0e03), (0x611, 0x4000), (0x619, 0x1_0000)]);
        let counts = Counts::read(Kind::Intel { model: 0x55 }, &mut msrs).unwrap();
        assert_eq!(counts.of(Domain::Memory).unwrap().microjoules, 1_000_000);
    }

    #[test]
    fn a_newer_servers_platform_counts_in_joules() {
        let mut msrs = Sim(&[(0x606, 0x000a_0e03), (0x611, 0x4000), (0x64d, 7)]);
        let counts = Counts::read(Kind::Intel { model: 0x8f }, &mut msrs).unwrap();
        assert_eq!(counts.of(Domain::Package).unwrap().microjoules, 1_000_000);
        assert_eq!(counts.of(Domain::Platform).unwrap().microjoules, 7_000_000);
    }

    #[test]
    fn a_small_atom_says_its_unit_in_microjoules() {
        // Units of 2^5 microjoules.
        let mut msrs = Sim(&[(0x606, 0x0000_0505), (0x611, 0x7a12)]);
        let counts = Counts::read(Kind::Intel { model: 0x37 }, &mut msrs).unwrap();
        let package = counts.of(Domain::Package).unwrap();
        assert_eq!(package.microjoules, 1_000_000);
        assert_eq!(package.range, 0xffff_ffff * 32);
    }

    #[test]
    fn amds_package_is_read() {
        // Units of 2^-16 J.
        let mut msrs = Sim(&[(0xc001_0299, 0x000a_1003), (0xc001_029b, 0x2_0000), (0x611, 1)]);
        let counts = Counts::read(Kind::Amd, &mut msrs).unwrap();
        assert_eq!(counts.of(Domain::Package).unwrap().microjoules, 2_000_000);
        assert_eq!(counts.of(Domain::Cores), None);
    }

    #[test]
    fn a_virtual_processor_has_none() {
        assert_eq!(Counts::read(LAPTOP, &mut Sim(&[])), None);
        assert_eq!(Counts::read(LAPTOP, &mut Sim(&[(0x606, 0), (0x611, 0)])), None);
        assert_eq!(Counts::read(LAPTOP, &mut Sim(&[(0x606, 0xa0e03)])), None);
    }
}
