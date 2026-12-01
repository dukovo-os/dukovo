// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Where the cards and the onboard devices are: the system slots (type
//! 9, DSP0134's 7.10), each with its name on the case and the PCI
//! address of what is in it, and the onboard devices (type 41, 7.42),
//! each with the name the maker gives it (`Integrated NIC 1`) and its
//! PCI address. Linux names a PCI function by the second in its `label`
//! and `index` files (drivers/pci/pci-label.c); the first is what
//! dmidecode shows of the slots.

use core::fmt;

use crate::{Str, Structure, kind};

/// A PCI function's address as the tables give it: segment group, bus,
/// device and function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address {
    /// The PCI segment group: 0 on most machines.
    pub segment: u16,
    /// The bus number.
    pub bus: u8,
    /// The device (bits 7 to 3) and function (bits 2 to 0).
    pub devfn: u8,
}

impl Address {
    /// The address at `offset` of `s`: the segment group's word, then
    /// the bus's byte and the device and function's. None when the
    /// structure is too short to have one, or when the bus and the
    /// device and function are 0xff, which the specification has for a
    /// slot that is not PCI's.
    fn at(s: &Structure<'_>, offset: usize) -> Option<Address> {
        let segment = s.word(offset)?;
        let bus = s.byte(offset + 2)?;
        let devfn = s.byte(offset + 3)?;
        (bus != 0xff || devfn != 0xff).then_some(Address { segment, bus, devfn })
    }

    /// The device number.
    pub fn device(self) -> u8 {
        self.devfn >> 3
    }

    /// The function number.
    pub fn function(self) -> u8 {
        self.devfn & 7
    }
}

impl fmt::Display for Address {
    /// As Linux writes a PCI address: `0000:3b:00.0`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:04x}:{:02x}:{:02x}.{:x}",
            self.segment,
            self.bus,
            self.device(),
            self.function()
        )
    }
}

/// Whether a slot is used, as the firmware saw it at boot (7.10.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Usage {
    /// Empty.
    Available,
    /// A card is in it.
    InUse,
    /// Neither free nor used: a slot whose lanes go to another (3.4).
    Unavailable,
    /// Other, unknown, or a value the specification does not have.
    Unknown,
}

impl Usage {
    fn of(byte: u8) -> Usage {
        match byte {
            0x03 => Usage::Available,
            0x04 => Usage::InUse,
            0x05 => Usage::Unavailable,
            _ => Usage::Unknown,
        }
    }

    /// The word for it, as `/kernel/firmware/slots` writes it.
    pub fn name(self) -> &'static str {
        match self {
            Usage::Available => "available",
            Usage::InUse => "in-use",
            Usage::Unavailable => "unavailable",
            Usage::Unknown => "unknown",
        }
    }
}

/// A system slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot<'a> {
    /// Its name on the case or the board: `PCIe Slot 3`, `SLOT6`.
    pub designation: Option<Str<'a>>,
    /// Its type (7.10.1): [`slot_type_name`] names it.
    pub kind: u8,
    /// Its data bus width (7.10.2): [`width_name`] names it.
    pub width: u8,
    /// Whether it is used.
    pub usage: Usage,
    /// The address of the PCI device in it, from SMBIOS 2.6.
    pub address: Option<Address>,
}

impl<'a> Slot<'a> {
    /// The slot `s` describes, if it is one.
    pub fn parse(s: &Structure<'a>) -> Option<Slot<'a>> {
        if s.kind != kind::SYSTEM_SLOTS {
            return None;
        }
        Some(Slot {
            designation: s.string(0x04),
            kind: s.byte(0x05)?,
            width: s.byte(0x06)?,
            usage: Usage::of(s.byte(0x07)?),
            address: Address::at(s, 0x0d),
        })
    }
}

/// An onboard device, as type 41 gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Onboard<'a> {
    /// Its name as the maker writes it: `Integrated NIC 1`, `Embedded
    /// SATA 1`.
    pub designation: Option<Str<'a>>,
    /// Its type (7.42.2), without the enabled bit: 5 is Ethernet.
    pub kind: u8,
    /// Whether it is turned on.
    pub enabled: bool,
    /// Which of its type it is, from 1; Linux's `index`. 0 is none.
    pub instance: u8,
    /// Its PCI address.
    pub address: Option<Address>,
}

impl<'a> Onboard<'a> {
    /// The onboard device `s` describes, if it is one.
    pub fn parse(s: &Structure<'a>) -> Option<Onboard<'a>> {
        if s.kind != kind::ONBOARD_DEVICES {
            return None;
        }
        let kind = s.byte(0x05)?;
        Some(Onboard {
            designation: s.string(0x04),
            kind: kind & 0x7f,
            enabled: kind & 0x80 != 0,
            instance: s.byte(0x06)?,
            address: Address::at(s, 0x07),
        })
    }
}

/// The name of slot type `kind` (7.10.1), as dmidecode gives it.
pub fn slot_type_name(kind: u8) -> Option<&'static str> {
    const LOW: [&str; 40] = [
        "Other",
        "Unknown",
        "ISA",
        "MCA",
        "EISA",
        "PCI",
        "PC Card (PCMCIA)",
        "VLB",
        "Proprietary",
        "Processor Card",
        "Proprietary Memory Card",
        "I/O Riser Card",
        "NuBus",
        "PCI-66",
        "AGP",
        "AGP 2x",
        "AGP 4x",
        "PCI-X",
        "AGP 8x",
        "M.2 Socket 1-DP",
        "M.2 Socket 1-SD",
        "M.2 Socket 2",
        "M.2 Socket 3",
        "MXM Type I",
        "MXM Type II",
        "MXM Type III",
        "MXM Type III-HE",
        "MXM Type IV",
        "MXM 3.0 Type A",
        "MXM 3.0 Type B",
        "PCI Express 2 SFF-8639 (U.2)",
        "PCI Express 3 SFF-8639 (U.2)",
        "PCI Express Mini 52-pin with bottom-side keep-outs",
        "PCI Express Mini 52-pin without bottom-side keep-outs",
        "PCI Express Mini 76-pin",
        "PCI Express 4 SFF-8639 (U.2)",
        "PCI Express 5 SFF-8639 (U.2)",
        "OCP NIC 3.0 Small Form Factor (SFF)",
        "OCP NIC 3.0 Large Form Factor (LFF)",
        "OCP NIC Prior to 3.0",
    ];
    const HIGH: [&str; 39] = [
        "PC-98/C20",
        "PC-98/C24",
        "PC-98/E",
        "PC-98/Local Bus",
        "PC-98/Card",
        "PCI Express",
        "PCI Express x1",
        "PCI Express x2",
        "PCI Express x4",
        "PCI Express x8",
        "PCI Express x16",
        "PCI Express 2",
        "PCI Express 2 x1",
        "PCI Express 2 x2",
        "PCI Express 2 x4",
        "PCI Express 2 x8",
        "PCI Express 2 x16",
        "PCI Express 3",
        "PCI Express 3 x1",
        "PCI Express 3 x2",
        "PCI Express 3 x4",
        "PCI Express 3 x8",
        "PCI Express 3 x16",
        // 0xb7 is not given a meaning.
        "",
        "PCI Express 4",
        "PCI Express 4 x1",
        "PCI Express 4 x2",
        "PCI Express 4 x4",
        "PCI Express 4 x8",
        "PCI Express 4 x16",
        "PCI Express 5",
        "PCI Express 5 x1",
        "PCI Express 5 x2",
        "PCI Express 5 x4",
        "PCI Express 5 x8",
        "PCI Express 5 x16",
        "PCI Express 6+",
        "EDSFF E1",
        "EDSFF E3",
    ];
    let name = match kind {
        0x30 => "CXL Flexbus 1.0",
        0x01..=0x28 => LOW[usize::from(kind - 0x01)],
        0xa0..=0xc6 => HIGH[usize::from(kind - 0xa0)],
        _ => return None,
    };
    (!name.is_empty()).then_some(name)
}

/// The name of slot data bus width `width` (7.10.2): `x8` for a PCIe
/// slot's lanes, `32 bit` for an older bus.
pub fn width_name(width: u8) -> Option<&'static str> {
    const NAMES: [&str; 14] = [
        "other", "unknown", "8 bit", "16 bit", "32 bit", "64 bit", "128 bit", "x1", "x2", "x4",
        "x8", "x12", "x16", "x32",
    ];
    NAMES.get(usize::from(width).checked_sub(1)?).copied()
}
