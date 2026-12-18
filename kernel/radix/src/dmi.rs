// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The firmware's SMBIOS tables (Phase 11e, ADR 0231): what the machine
//! is, as its maker names it.
//!
//! At boot the kernel logs the tables' version, the machine as Linux does
//! (`DMI: <maker> <product>/<board>, BIOS <version> <date>`) and how many
//! of its memory slots are filled, and keeps what Linux keeps for
//! `/sys/class/dmi/id`, which `/kernel/class/dmi/id` shows ([`files`]).
//! The serial numbers and the UUID are not there: Linux shows them to
//! root alone, and the VFS has no owners, so they are read with the
//! tables whole through the platform capability's `smbios`, as dmidecode
//! reads Linux's `/sys/firmware/dmi/tables`.
//!
//! It keeps the system slots and the onboard devices too (ADR 0666): an
//! enabled onboard device names its PCI function in that function's
//! `label` and `index`, as Linux's do (drivers/pci/pci-label.c), and the
//! slots are `/kernel/firmware/slots`, which hardware(8) reads to say
//! which card is in which slot.

use core::fmt;

use radix_hal::{Platform, Smbios};
use radix_hw::pci;
use radix_klog::info;
use radix_smbios::memory::MemoryDevice;
use radix_smbios::slots::{Onboard, Slot};
use radix_smbios::{Entry, Field, Ids, Str, Table, kind};
use radix_sync::Once;

use crate::Arch;

static IDS: Once<Ids<'static>> = Once::new();
static MEMORY: Once<Memory> = Once::new();
static DIMMS: Once<Dimms> = Once::new();
static PLACES: Once<Places> = Once::new();

/// The most populated memory devices kept apart, for the errors counted
/// by device ([`crate::ras`]); devices past them are counted together.
pub const MAX_DIMMS: usize = 64;

/// A populated memory device: its SMBIOS handle, which the errors the
/// firmware reports name, and what the tables call it.
#[derive(Clone, Copy, Debug)]
pub struct Dimm {
    pub handle: u16,
    /// Where it is on the board (`DIMM_A1`), if the tables say.
    pub locator: Option<Str<'static>>,
    /// Its size in bytes, if they say.
    pub size: Option<u64>,
}

/// The populated memory devices, in the tables' order.
pub struct Dimms {
    devices: [Option<Dimm>; MAX_DIMMS],
    len: usize,
}

impl Dimms {
    /// The devices, in the order of the tables.
    pub fn all(&self) -> impl Iterator<Item = &Dimm> {
        self.devices[..self.len].iter().flatten()
    }

    /// How many devices there are.
    pub fn len(&self) -> usize {
        self.len
    }

    /// The `index`th device.
    pub fn nth(&self, index: usize) -> Option<&Dimm> {
        self.devices[..self.len].get(index)?.as_ref()
    }

    /// The device with SMBIOS handle `handle`.
    pub fn by_handle(&self, handle: u16) -> Option<&Dimm> {
        self.all().find(|dimm| dimm.handle == handle)
    }
}

/// The most system slots, and the most onboard devices, kept; the rest
/// are left out.
const MAX_PLACES: usize = 64;

/// The system slots and the enabled onboard devices, in the tables'
/// order.
struct Places {
    slots: [Option<Slot<'static>>; MAX_PLACES],
    onboard: [Option<Onboard<'static>>; MAX_PLACES],
}

impl Places {
    /// The places `table` lists.
    fn read(table: &Table<'static>) -> Places {
        let mut places = Places { slots: [None; MAX_PLACES], onboard: [None; MAX_PLACES] };
        let found = table.of(kind::SYSTEM_SLOTS).filter_map(|s| Slot::parse(&s));
        for (place, slot) in places.slots.iter_mut().zip(found) {
            *place = Some(slot);
        }
        // Linux keeps the enabled devices alone (dmi_save_extended_devices),
        // so a turned-off one names no function.
        let found = table
            .of(kind::ONBOARD_DEVICES)
            .filter_map(|s| Onboard::parse(&s))
            .filter(|d| d.enabled);
        for (place, device) in places.onboard.iter_mut().zip(found) {
            *place = Some(device);
        }
        places
    }
}

/// The memory devices the tables list, as the SMBus's SPD EEPROMs are
/// found by them (ADR 0232).
#[derive(Clone, Copy, Debug)]
pub struct Memory {
    /// The devices listed: the slots, filled or not, or soldered chips.
    pub slots: usize,
    /// The filled ones whose kind the tables say.
    pub modules: usize,
    /// Their kind (DSP0134's 7.18.2), if they are all of one.
    pub kind: Option<u8>,
}

/// Reads the tables the platform found, and logs what they say.
pub fn init() {
    let Some(Smbios { entry, table }) = Arch::smbios() else {
        info!("SMBIOS: no tables the kernel can use");
        return;
    };
    let Some(entry) = Entry::parse(entry) else { return };
    info!("{entry} present.");
    let table = Table::new(table, entry.count);
    let ids = Ids::read(&table, entry.version());
    info!("DMI: {}", Machine(&ids));
    let (mut slots, mut filled) = (0, 0);
    let mut memory = Memory { slots: 0, modules: 0, kind: None };
    let mut mixed = false;
    let mut dimms = Dimms { devices: [None; MAX_DIMMS], len: 0 };
    for structure in table.of(kind::MEMORY_DEVICE) {
        let Some(device) = MemoryDevice::parse(&structure) else { continue };
        slots += 1;
        filled += usize::from(device.is_present());
        if device.is_present() && dimms.len < MAX_DIMMS {
            dimms.devices[dimms.len] =
                Some(Dimm { handle: structure.handle, locator: device.locator, size: device.size });
            dimms.len += 1;
        }
        // Kinds 1 and 2 are "Other" and "Unknown".
        if device.is_present() && device.kind > 2 {
            memory.modules += 1;
            mixed |= memory.kind.is_some_and(|kind| kind != device.kind);
            memory.kind = Some(device.kind);
        }
    }
    if slots > 0 {
        info!("DMI: Memory slots populated: {filled}/{slots}");
    }
    memory.slots = slots;
    if mixed {
        memory.kind = None;
    }
    let _ = IDS.set(ids);
    let _ = MEMORY.set(memory);
    let _ = DIMMS.set(dimms);
    let _ = PLACES.set(Places::read(&table));
}

/// The enabled onboard device at PCI function `address`, as the tables
/// name it: its name, if they give one (Linux's `label`), and which of
/// its kind it is (`index`).
pub fn onboard_at(address: pci::Address) -> Option<(Option<Str<'static>>, u8)> {
    let device = PLACES.get()?.onboard.iter().flatten().find(|device| {
        device.address.is_some_and(|at| {
            at.segment == address.segment
                && at.bus == address.bus
                && at.device() == address.device
                && at.function() == address.function
        })
    })?;
    Some((device.designation, device.instance))
}

/// Calls `slot` for each system slot the tables list, in their order.
pub fn slots(slot: &mut dyn FnMut(&Slot<'static>)) {
    for found in PLACES.get().into_iter().flat_map(|places| places.slots.iter().flatten()) {
        slot(found);
    }
}

/// The populated memory devices the tables list, if there are tables.
pub fn dimms() -> Option<&'static Dimms> {
    DIMMS.get()
}

/// The populated memory device with SMBIOS handle `handle`.
pub fn dimm_by_handle(handle: u16) -> Option<Dimm> {
    DIMMS.get()?.by_handle(handle).copied()
}

/// The memory devices the tables list, if there are tables.
pub fn memory() -> Option<Memory> {
    MEMORY.get().copied()
}

/// The machine's maker, as the tables name it (`sys_vendor`), if they
/// do.
pub fn sys_vendor() -> Option<&'static [u8]> {
    IDS.get().and_then(|ids| ids.sys_vendor).map(|name| name.0)
}

/// The machine's name, as the tables name it (`product_name`), if they
/// do.
pub fn product_name() -> Option<&'static [u8]> {
    IDS.get().and_then(|ids| ids.product_name).map(|name| name.0)
}

/// Whether there are tables, so `/kernel/class/dmi` has files.
pub fn found() -> bool {
    IDS.get().is_some()
}

/// Calls `file` for each file of `/kernel/class/dmi/id` there is, as
/// Linux names them, in the order of their names: without the serial
/// numbers and the UUID.
pub fn files(file: &mut dyn FnMut(&'static str, Field<'static>)) {
    let Some(ids) = IDS.get() else { return };
    for (name, field) in ids.fields(false) {
        file(name, field);
    }
}

/// The machine, as Linux's boot line names it.
struct Machine<'a>(&'a Ids<'static>);

impl fmt::Display for Machine<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ids = self.0;
        let or_none = |s: Option<Str<'static>>| s.unwrap_or(Str(b""));
        write!(f, "{} {}", or_none(ids.sys_vendor), or_none(ids.product_name))?;
        if let Some(board) = ids.board_name {
            write!(f, "/{board}")?;
        }
        write!(f, ", BIOS {} {}", or_none(ids.bios_version), or_none(ids.bios_date))
    }
}
