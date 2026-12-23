// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What an SFP or SFP+ module says it is (SFF-8472's first memory, as
//! SFF-8079 has it), and what that asks of the card. Every module is taken,
//! whoever made it.

/// The bytes of a module's memory that say its kind.
pub(crate) const KIND_BYTES: usize = 16;
/// Where the rest of what says an active cable's kind is.
pub(crate) const CABLE_SPEC: u8 = 0x3c;
/// Where its maker's name and part number are.
pub(crate) const VENDOR_NAME: u8 = 20;
pub(crate) const PART_NUMBER: u8 = 40;

const COMPLIANCE_10G: usize = 3;
const COMPLIANCE_1G: usize = 6;
const CABLE: usize = 8;
const BIT_RATE: usize = 12;
const KILOMETERS: usize = 14;
const HUNDREDS_OF_METERS: usize = 15;

const SR: u8 = 1 << 4;
const LR: u8 = 1 << 5;
const SX: u8 = 1 << 0;
const LX: u8 = 1 << 1;
const BASE_T: u8 = 1 << 3;
const BX10: u8 = 1 << 6;
const PASSIVE: u8 = 1 << 2;
const ACTIVE: u8 = 1 << 3;
const LIMITING: u8 = 1 << 2;
/// The nominal rate of a 10.3 GBd module, in units of 100 MBd.
const TEN_GIGABIT_RATE: u8 = 0x67;

/// What a module is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kind {
    pub name: &'static str,
    /// A cable without optics, which the NVM has a sequence of its own for.
    pub passive: bool,
    pub ten_gigabit: bool,
    pub one_gigabit: bool,
}

impl Kind {
    const fn new(name: &'static str, ten_gigabit: bool, one_gigabit: bool) -> Kind {
        Kind { name, passive: false, ten_gigabit, one_gigabit }
    }

    /// Whether an X550EM can run it: not copper, nor what names nothing it
    /// knows.
    pub fn x550em_drives(self) -> bool {
        !matches!(self.name, "1000BASE-T" | "unnamed kind of")
    }

    /// The kind of the module whose first bytes are `id`, and whose byte
    /// [`CABLE_SPEC`] is `spec`.
    pub fn of(id: &[u8; KIND_BYTES], spec: u8) -> Kind {
        let (ten, one, cable) = (id[COMPLIANCE_10G], id[COMPLIANCE_1G], id[CABLE]);
        let long_haul = id[KILOMETERS] > 0 || id[HUNDREDS_OF_METERS] >= 10;
        if cable & PASSIVE != 0 {
            Kind { passive: true, ..Kind::new("passive direct-attach cable", true, true) }
        } else if cable & ACTIVE != 0 {
            let name = if spec & LIMITING != 0 {
                "limiting active direct-attach cable"
            } else {
                "linear active direct-attach cable"
            };
            Kind::new(name, true, true)
        } else if ten & SR != 0 {
            Kind::new("10GBASE-SR", true, one & SX != 0)
        } else if ten & LR != 0 {
            Kind::new("10GBASE-LR", true, one & LX != 0)
        } else if one & BASE_T != 0 {
            Kind::new("1000BASE-T", false, true)
        } else if one & SX != 0 {
            Kind::new("1000BASE-SX", false, true)
        } else if one & LX != 0 {
            Kind::new("1000BASE-LX", false, true)
        } else if ten == 0 && id[BIT_RATE] == TEN_GIGABIT_RATE && long_haul {
            // SFF-8472 has no bit for 10GBASE-BX: its rate and reach tell.
            Kind::new("10GBASE-BX", true, false)
        } else if one & BX10 != 0 {
            Kind::new("1000BASE-BX", false, true)
        } else {
            Kind::new("unnamed kind of", true, false)
        }
    }
}
