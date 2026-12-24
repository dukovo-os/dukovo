// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Tests of the register and DMA types and of PCI enumeration, against a
//! simulated configuration space.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::vec::Vec;

use crate::pci::card::{self, NoRoom, Windows};
use crate::pci::{self, Address, Bar, CONFIG_SIZE, Function, Given, Msi, MsiX};
use crate::{Dma, Mmio, MsiMessage, Registers};

/// A simulated ECAM window of one bus: per-function configuration bytes,
/// with BARs that keep only the bits their size allows.
struct Bus {
    config: Mutex<BTreeMap<usize, Vec<u8>>>,
    /// Per (function offset, BAR register): the mask of writable bits.
    bar_masks: BTreeMap<(usize, usize), u32>,
}

impl Bus {
    fn new() -> Bus {
        Bus { config: Mutex::new(BTreeMap::new()), bar_masks: BTreeMap::new() }
    }

    fn add(&mut self, device: u8, function: u8, bytes: &[(usize, &[u8])]) -> usize {
        let base = (usize::from(device) << 15) | (usize::from(function) << 12);
        let mut config = std::vec![0u8; CONFIG_SIZE];
        for (offset, data) in bytes {
            config[*offset..*offset + data.len()].copy_from_slice(data);
        }
        self.config.lock().unwrap().insert(base, config);
        base
    }
}

impl Registers for Bus {
    fn read(&self, offset: usize, size: usize) -> u64 {
        let base = offset & !(CONFIG_SIZE - 1);
        let config = self.config.lock().unwrap();
        let Some(bytes) = config.get(&base) else { return u64::MAX >> (64 - 8 * size) };
        let at = offset - base;
        let mut value = 0u64;
        for i in 0..size {
            value |= u64::from(bytes[at + i]) << (8 * i);
        }
        value
    }

    fn write(&self, offset: usize, size: usize, value: u64) {
        let base = offset & !(CONFIG_SIZE - 1);
        let at = offset - base;
        let mut value = value;
        if size == 4 && (0x10..0x28).contains(&at) {
            // An unimplemented BAR is hard-wired to 0.
            let mask = self.bar_masks.get(&(base, at)).copied().unwrap_or(0);
            let old = self.read(offset, 4) as u32;
            // The low bits of a BAR's first register are read-only flags;
            // the upper half of a 64-bit BAR has none.
            let flags = if mask == u32::MAX { 0 } else { old & 0xf };
            value = u64::from((value as u32 & mask) | flags);
        }
        let mut config = self.config.lock().unwrap();
        let Some(bytes) = config.get_mut(&base) else { return };
        for i in 0..size {
            bytes[at + i] = (value >> (8 * i)) as u8;
        }
    }
}

/// Plain registers that keep what is written.
struct Memory(Mutex<Vec<u8>>);

impl Registers for Memory {
    fn read(&self, offset: usize, size: usize) -> u64 {
        let bytes = self.0.lock().unwrap();
        (0..size).fold(0, |value, i| value | u64::from(bytes[offset + i]) << (8 * i))
    }

    fn write(&self, offset: usize, size: usize, value: u64) {
        let mut bytes = self.0.lock().unwrap();
        for i in 0..size {
            bytes[offset + i] = (value >> (8 * i)) as u8;
        }
    }
}

fn le16(v: u16) -> [u8; 2] {
    v.to_le_bytes()
}

fn le32(v: u32) -> [u8; 4] {
    v.to_le_bytes()
}

/// A bus with a virtio-blk-like function at 00:02.0 (a 16 KiB 64-bit
/// memory BAR 4, an I/O BAR 0, MSI-X with 2 entries in BAR 4 and a
/// vendor capability) and a two-function device at 00:03.
fn bus() -> Arc<Bus> {
    let mut bus = Bus::new();
    let virtio = bus.add(
        2,
        0,
        &[
            (0x00, &le16(0x1af4)),
            (0x02, &le16(0x1042)),
            (0x06, &le16(1 << 4)),
            (0x0b, &[0x01]),
            (0x0a, &[0x00]),
            (0x10, &le32(0xc001)),
            (0x20, &le32(0xfe00_000c)),
            (0x24, &le32(0x1)),
            (0x34, &[0x40]),
            // MSI-X at 0x40: 2 entries, table in BAR 4 at 0x2000.
            (0x40, &[0x11, 0x50]),
            (0x42, &le16(1)),
            (0x44, &le32(0x2004)),
            (0x48, &le32(0x3004)),
            // A vendor capability at 0x50, ending the list.
            (0x50, &[0x09, 0x00, 0x10, 0x01]),
        ],
    );
    bus.bar_masks.insert((virtio, 0x10), 0xffff_ffe0);
    bus.bar_masks.insert((virtio, 0x20), 0xffff_c000);
    bus.bar_masks.insert((virtio, 0x24), 0xffff_ffff);
    bus.add(3, 0, &[(0x00, &le16(0x8086)), (0x02, &le16(0x2922)), (0x0e, &[0x80])]);
    bus.add(3, 1, &[(0x00, &le16(0x8086)), (0x02, &le16(0x2930))]);
    // Function 1 of a device without function 0 is never looked at.
    bus.add(4, 1, &[(0x00, &le16(0x1234))]);
    Arc::new(bus)
}

fn functions(bus: &Arc<Bus>) -> Vec<Function> {
    let mut found = Vec::new();
    let window = Mmio::fake(bus.clone(), pci::BUS_SIZE);
    pci::scan(0, 0, 0, &mut |_| Some(window.clone()), &mut |_| false, &mut |f, _| found.push(f));
    found
}

#[test]
fn scan_finds_functions_in_order() {
    let found = functions(&bus());
    let addresses: Vec<String> = found.iter().map(|f| f.address().to_string()).collect();
    assert_eq!(addresses, ["0000:00:02.0", "0000:00:03.0", "0000:00:03.1"]);
    assert_eq!(found[0].vendor_id(), 0x1af4);
    assert_eq!(found[0].device_id(), 0x1042);
    assert_eq!(found[0].class(), (1, 0, 0));
    assert!(found[1].multifunction());
}

#[test]
fn bars_are_sized() {
    let found = functions(&bus());
    let virtio = &found[0];
    assert_eq!(virtio.bar(0), Some(Bar::Io { port: 0xc000, size: 0x20 }));
    assert_eq!(
        virtio.bar(4),
        Some(Bar::Memory { address: 0x1_fe00_0000, size: 0x4000, prefetchable: true })
    );
    assert_eq!(virtio.bar(5), None, "the upper half of a 64-bit BAR is not a BAR");
    assert_eq!(virtio.bar(1), None);
    // Sizing put the original values back.
    assert_eq!(virtio.read32(0x20), 0xfe00_000c);
    assert_eq!(virtio.read32(0x24), 0x1);
}

/// A function Hyper-V passes through: its own header reads all ones
/// where the host gives what it is.
#[test]
fn a_passed_through_function_reads_what_its_host_gives() {
    let mut bus = Bus::new();
    let base = bus.add(
        0,
        0,
        &[
            (0x00, &le32(u32::MAX)),
            (0x06, &le16(1 << 4)),
            (0x08, &le32(u32::MAX)),
            (0x10, &le32(0xc000_000c)),
            (0x14, &le32(0x2)),
            (0x2c, &le32(u32::MAX)),
            (0x30, &le32(u32::MAX)),
            (0x34, &[0x40]),
            (0x3c, &le16(0xffff)),
            (0x40, &[0x11, 0x00]),
            (0x42, &le16(3)),
            (0x44, &le32(0x1_0000)),
        ],
    );
    bus.bar_masks.insert((base, 0x10), 0xfff0_0000);
    bus.bar_masks.insert((base, 0x14), 0xffff_ffff);
    let bus = Arc::new(bus);
    let config = Mmio::fake(bus.clone(), CONFIG_SIZE);
    let address = Address { segment: 1, bus: 0, device: 0, function: 0 };
    // A missing function to a plain probe.
    assert!(Function::probe(address, config.clone()).is_none());
    let given = Given {
        vendor: 0x1414,
        device: 0x00ba,
        revision: 1,
        prog_if: 0,
        subclass: 0,
        class: 2,
        subsystem: 0x00ba_1414,
    };
    let function = Function::probe_given(address, config, given).unwrap();
    assert_eq!((function.vendor_id(), function.device_id()), (0x1414, 0x00ba));
    assert_eq!(function.read32(0), 0x00ba_1414);
    assert_eq!(function.class(), (2, 0, 0));
    assert_eq!(function.revision(), 1);
    assert_eq!(function.subsystem(), (0x1414, 0x00ba));
    // No ROM, and no legacy interrupt.
    assert_eq!(function.read32(0x30), 0);
    assert_eq!(function.read16(0x3c), 0);
    // The rest is the function's own: its BARs and its capabilities.
    assert_eq!(
        function.bar(0),
        Some(Bar::Memory { address: 0x2_c000_0000, size: 0x10_0000, prefetchable: true })
    );
    assert_eq!(MsiX::find(&function).map(|m| m.entries()), Some(4));
    // Writes to what the host gives are dropped; others reach it.
    function.write32(0x2c, 0);
    function.write16(0x00, 0);
    assert_eq!(bus.read(0x2c, 4), u64::from(u32::MAX));
    assert_eq!(bus.read(0x00, 4), u64::from(u32::MAX));
    function.set_command(0x6);
    assert_eq!(bus.read(0x04, 2), 0x6);
    // Its registers still answer once its DMA is stopped.
    function.stop_dma();
    assert_eq!(bus.read(0x04, 2), 0x2);
}

#[test]
fn capabilities_and_msix() {
    let found = functions(&bus());
    let virtio = &found[0];
    let caps: Vec<(u8, usize)> = virtio.capabilities().collect();
    assert_eq!(caps, [(0x11, 0x40), (0x09, 0x50)]);
    assert!(Msi::find(virtio).is_none());
    let msix = MsiX::find(virtio).unwrap();
    assert_eq!(msix.entries(), 2);
    assert_eq!(msix.table_location(), (4, 0x2000));
    msix.enable_masked(virtio);
    assert_eq!(virtio.read16(0x42) & 0xc000, 0xc000);
    msix.unmask_all(virtio);
    assert_eq!(virtio.read16(0x42) & 0xc000, 0x8000);

    let window = Mmio::fake(Arc::new(Memory(Mutex::new(std::vec![0u8; 64]))), 64);
    let message = MsiMessage { address: 0xfee0_0000, data: 0x51 };
    msix.set_entry(&window, 1, message);
    assert_eq!(window.read32(16), 0xfee0_0000);
    assert_eq!(window.read32(20), 0);
    assert_eq!(window.read32(24), 0x51);
    assert_eq!(window.read32(28), 0, "the entry is unmasked");
    msix.mask_entry(&window, 1);
    assert_eq!(window.read32(28), 1);
}

#[test]
fn a_looping_capability_list_ends() {
    let mut bus = Bus::new();
    bus.add(
        0,
        0,
        &[(0x00, &le16(1)), (0x06, &le16(1 << 4)), (0x34, &[0x40]), (0x40, &[0x05, 0x40])],
    );
    let bus = Arc::new(bus);
    let found = functions(&bus);
    assert_eq!(found[0].capabilities().count(), 48);
}

#[test]
fn bridges_lead_to_their_buses_once() {
    struct Buses(BTreeMap<usize, Arc<Bus>>);
    let mut zero = Bus::new();
    // A bridge on bus 0 to bus 1, and one on bus 1 back to bus 0.
    zero.add(1, 0, &[(0x00, &le16(0x8086)), (0x0e, &[0x01]), (0x19, &[1])]);
    let mut one = Bus::new();
    one.add(0, 0, &[(0x00, &le16(0x1af4)), (0x0e, &[0x01]), (0x19, &[0])]);
    let buses = Buses(BTreeMap::from([(0, Arc::new(zero)), (1, Arc::new(one))]));
    let mut found = Vec::new();
    let mut map = |bus: u8| {
        buses
            .0
            .get(&usize::from(bus))
            .map(|b| Mmio::fake(b.clone() as Arc<dyn Registers>, pci::BUS_SIZE))
    };
    pci::scan(0, 0, 255, &mut map, &mut |_| false, &mut |f, _| found.push(f.address()));
    assert_eq!(
        found,
        [
            Address { segment: 0, bus: 0, device: 1, function: 0 },
            Address { segment: 0, bus: 1, device: 0, function: 0 }
        ]
    );
}

/// Simulated buses of one segment, by number.
struct Machine(BTreeMap<u8, Arc<Bus>>);

impl Machine {
    /// A device on `bus` whose function 0 is a bridge to `secondary`.
    fn bridge(&mut self, bus: u8, device: u8, secondary: u8) {
        let config: &[(usize, &[u8])] = &[
            (0x00, &le16(0x8086)),
            (0x0b, &[0x06]),
            (0x0a, &[0x04]),
            (0x0e, &[0x01]),
            (0x19, &[secondary]),
        ];
        self.bus(bus).add(device, 0, config);
    }

    /// A device on `bus` whose function 0 is an endpoint.
    fn endpoint(&mut self, bus: u8, device: u8) {
        self.bus(bus).add(device, 0, &[(0x00, &le16(0x1af4)), (0x02, &le16(0x1042))]);
    }

    fn bus(&mut self, bus: u8) -> &mut Bus {
        let bus = self.0.entry(bus).or_insert_with(|| Arc::new(Bus::new()));
        Arc::get_mut(bus).unwrap()
    }

    /// Scans buses `first..=last`: what was found, with its root bus, and
    /// which buses were asked whether a device answers.
    fn scan(&self, first: u8, last: u8) -> (Vec<(String, u8)>, Vec<u8>) {
        let mut found = Vec::new();
        let mut asked = Vec::new();
        let mut map = |bus: u8| {
            self.0.get(&bus).map(|b| Mmio::fake(b.clone() as Arc<dyn Registers>, pci::BUS_SIZE))
        };
        let mut answers = |bus: u8| {
            asked.push(bus);
            let regs: Arc<dyn Registers> = match self.0.get(&bus) {
                Some(b) => b.clone(),
                None => Arc::new(Bus::new()),
            };
            pci::bus_answers(&mut |offset| regs.read(offset, 4) as u32)
        };
        pci::scan(0, first, last, &mut map, &mut answers, &mut |f, root| {
            found.push((f.address().to_string(), root));
        });
        (found, asked)
    }
}

#[test]
fn every_root_bus_is_walked() {
    let mut machine = Machine(BTreeMap::new());
    // The first root: a host bridge and a bridge to bus 1.
    machine.endpoint(0, 0);
    machine.bridge(0, 1, 1);
    machine.endpoint(1, 0);
    // A second root, as a Xeon Scalable's PCIe stack: a root port to 0x18.
    machine.bridge(0x17, 0, 0x18);
    machine.endpoint(0x18, 0);
    // A third, as an EPYC quadrant's, whose first device is not device 0.
    machine.endpoint(0x40, 3);
    let (found, asked) = machine.scan(0, 255);
    let found: Vec<(&str, u8)> = found.iter().map(|(a, r)| (a.as_str(), *r)).collect();
    assert_eq!(
        found,
        [
            ("0000:00:00.0", 0),
            ("0000:00:01.0", 0),
            ("0000:01:00.0", 0),
            ("0000:17:00.0", 0x17),
            ("0000:18:00.0", 0x17),
            ("0000:40:03.0", 0x40),
        ]
    );
    // Every bus the first walk did not reach is asked about once, roots
    // included, but not one a root's walk reached first.
    assert!(!asked.iter().any(|bus| [0, 1, 0x18].contains(bus)), "{asked:?}");
    assert!(asked.contains(&0x17) && asked.contains(&0x40));
    assert_eq!(asked.len(), 256 - 3);
}

#[test]
fn roots_outside_the_window_are_left_alone() {
    let mut machine = Machine(BTreeMap::new());
    machine.endpoint(0, 0);
    machine.endpoint(0x40, 0);
    let (found, asked) = machine.scan(0, 0x3f);
    assert_eq!(found, [("0000:00:00.0".to_string(), 0)]);
    assert!(!asked.contains(&0x40));
    // A window that starts above bus 0 is walked from its own first bus.
    let (found, _) = machine.scan(0x40, 0x7f);
    assert_eq!(found, [("0000:40:00.0".to_string(), 0x40)]);
}

#[test]
fn a_bus_two_roots_lead_to_is_walked_once() {
    let mut machine = Machine(BTreeMap::new());
    machine.bridge(0, 0, 1);
    machine.endpoint(1, 0);
    // A root whose bridge leads back to bus 1, walked already, and one
    // whose bridge leads below it, to a bus asked about before it.
    machine.bridge(0x20, 0, 1);
    machine.bridge(0x30, 0, 5);
    machine.endpoint(5, 0);
    let (found, _) = machine.scan(0, 255);
    let found: Vec<(&str, u8)> = found.iter().map(|(a, r)| (a.as_str(), *r)).collect();
    assert_eq!(
        found,
        [
            ("0000:00:00.0", 0),
            ("0000:01:00.0", 0),
            ("0000:05:00.0", 5),
            ("0000:20:00.0", 0x20),
            ("0000:30:00.0", 0x30),
        ]
    );
}

#[test]
fn a_bus_answers_only_with_a_real_id() {
    let mut reads = Vec::new();
    let mut empty = |offset: usize| {
        reads.push(offset);
        u32::MAX
    };
    assert!(!pci::bus_answers(&mut empty));
    // Function 0 of each of the 32 devices, nothing else.
    assert_eq!(reads, (0..32).map(|device| device << 15).collect::<Vec<_>>());
    for bad in [0, 0x0000_ffff, 0xffff_0000] {
        assert!(!pci::bus_answers(&mut |_| bad), "{bad:#x}");
    }
    assert!(pci::bus_answers(&mut |offset| if offset == 7 << 15 { 0x1042_1af4 } else { u32::MAX }));
}

#[test]
#[should_panic(expected = "outside")]
fn register_accesses_are_checked() {
    let window = Mmio::fake(bus(), 64);
    window.read32(64);
}

#[test]
#[should_panic(expected = "outside")]
fn misaligned_register_accesses_are_refused() {
    let window = Mmio::fake(bus(), 64);
    window.read32(2);
}

#[test]
#[should_panic(expected = "unaligned")]
fn accesses_are_aligned_in_memory_not_only_in_their_window() {
    let window = Mmio::fake(bus(), 64).window(2, 16).unwrap();
    window.read32(0);
}

#[test]
fn windows_stay_inside() {
    let window = Mmio::fake(bus(), 64);
    assert!(window.window(32, 32).is_some());
    assert!(window.window(33, 32).is_none());
    assert!(window.window(usize::MAX, 2).is_none());
}

#[test]
fn dma_memory_round_trips() {
    let dma = Dma::fake(100);
    dma.write32(4, 0xdead_beef);
    dma.write(10, b"hello");
    assert_eq!(dma.read32(4), 0xdead_beef);
    let mut out = [0u8; 5];
    dma.read(10, &mut out);
    assert_eq!(&out, b"hello");
    let mut seen = [0u8; 5];
    crate::fake_memory(dma.phys() + 10, &mut seen);
    assert_eq!(&seen, b"hello");
    dma.zero();
    assert_eq!(dma.read64(0), 0);
    assert_eq!(dma.read8(99), 0);
}

#[test]
#[should_panic(expected = "outside")]
fn dma_accesses_are_checked() {
    let dma = Dma::fake(16);
    dma.write64(16, 1);
}

/// CRC-32C a bit at a time, as RFC 3720 defines it.
fn crc32c_bits(crc: u32, data: &[u8]) -> u32 {
    let mut crc = crc;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0x82f6_3b78 } else { crc >> 1 };
        }
    }
    crc
}

#[test]
fn crc32c_matches_its_definition() {
    let Some(_) = crate::crc32c::crc32c(0, b"") else {
        std::eprintln!("no CRC-32C instruction here");
        return;
    };
    // RFC 3720, B.4: 32 bytes of zeros, of ones, counting up and down.
    let up: Vec<u8> = (0..32).collect();
    let down: Vec<u8> = (0..32).rev().collect();
    for (data, sum) in [
        (&[0u8; 32][..], 0x8a91_36aa),
        (&[0xff; 32][..], 0x62a8_ab43),
        (&up, 0x46dd_794e),
        (&down, 0x113f_db5c),
    ] {
        assert_eq!(!crate::crc32c::crc32c(!0, data).unwrap(), sum);
    }
    // Every length around the three runs of a pass, from any register.
    let mut seed = 0x1234_5678_9abc_def1u64;
    let data: Vec<u8> = (0..3 * 4080 + 200)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as u8
        })
        .collect();
    for len in (0..64).chain(4000..4200).chain([8160, 8161, 12_240, 12_340]) {
        for (start, crc) in [(0, 0), (3, !0), (5, 0xdead_beef)] {
            let part = &data[start..start + len];
            assert_eq!(crate::crc32c::crc32c(crc, part), Some(crc32c_bits(crc, part)), "{len}");
        }
    }
}

#[test]
fn bmi2_shifts_as_the_others_do() {
    let Some(bmi2) = crate::bmi2::Bmi2::get() else {
        std::eprintln!("no BMI2 here");
        return;
    };
    for value in [0, 1, 0x8000_0000_0000_0001, 0x0123_4567_89ab_cdef, !0] {
        // The count is taken modulo 64, as by `wrapping_shl`.
        for count in (0..130).chain([u32::MAX - 1, u32::MAX]) {
            assert_eq!(bmi2.shl(value, count), value.wrapping_shl(count), "{value:x} << {count}");
            assert_eq!(bmi2.shr(value, count), value.wrapping_shr(count), "{value:x} >> {count}");
        }
    }
}

/// A function at 00:05.0 with `extended` placed in its extended space:
/// (offset, header) pairs.
fn function_with_extended(header_type: u8, extended: &[(usize, u32)]) -> Function {
    let mut bus = Bus::new();
    let mut bytes: Vec<(usize, Vec<u8>)> =
        std::vec![(0x00, le16(0x8086).to_vec()), (0x0e, std::vec![header_type]),];
    for (offset, header) in extended {
        bytes.push((*offset, le32(*header).to_vec()));
    }
    let bytes: Vec<(usize, &[u8])> = bytes.iter().map(|(o, b)| (*o, b.as_slice())).collect();
    bus.add(5, 0, &bytes);
    let window = Mmio::fake(Arc::new(bus), pci::BUS_SIZE);
    let address = Address { segment: 0, bus: 0, device: 5, function: 0 };
    let config = window.window(address.offset_in_bus(), CONFIG_SIZE).unwrap();
    Function::attach(address, config).unwrap()
}

/// An extended capability header.
fn extended_header(id: u16, version: u32, next: u32) -> u32 {
    u32::from(id) | version << 16 | next << 20
}

#[test]
fn extended_capabilities_are_walked_in_order() {
    let function = function_with_extended(
        0,
        &[
            (0x100, extended_header(0x0001, 2, 0x140)),
            (0x140, extended_header(0x001d, 1, 0x1a0)),
            // The low two bits of the next offset are ignored.
            (0x1a0, extended_header(0x0019, 1, 0)),
        ],
    );
    let found: Vec<(u16, u8, usize)> = function.extended_capabilities().collect();
    assert_eq!(found, [(0x0001, 2, 0x100), (0x001d, 1, 0x140), (0x0019, 1, 0x1a0)]);
    assert_eq!(function.find_extended_capability(0x001d), Some(0x140));
    assert_eq!(function.find_extended_capability(0x0002), None);
    let ignored = function_with_extended(
        0,
        &[(0x100, extended_header(1, 1, 0x143)), (0x140, extended_header(2, 1, 0))],
    );
    assert_eq!(ignored.extended_capabilities().count(), 2);
}

#[test]
fn a_looping_extended_list_ends() {
    let function = function_with_extended(
        0,
        &[(0x100, extended_header(1, 1, 0x140)), (0x140, extended_header(2, 1, 0x100))],
    );
    assert_eq!(function.extended_capabilities().count(), 960);
    assert_eq!(function.find_extended_capability(2), Some(0x140));
}

#[test]
fn an_empty_or_broken_extended_list_ends() {
    // A zero header at 0x100: no extended capabilities.
    let none = function_with_extended(0, &[]);
    assert_eq!(none.extended_capabilities().count(), 0);
    // All ones: a device that does not answer in extended space.
    let ones = function_with_extended(0, &[(0x100, u32::MAX)]);
    assert_eq!(ones.extended_capabilities().count(), 0);
    // A next offset below 0x100 ends the list after its own entry.
    let below = function_with_extended(0, &[(0x100, extended_header(1, 1, 0x0fc))]);
    assert_eq!(below.extended_capabilities().collect::<Vec<_>>(), [(1, 1, 0x100)]);
    // So does one past the last dword, and one pointing at a zero header.
    let past = function_with_extended(0, &[(0x100, extended_header(1, 1, 0xfff))]);
    assert_eq!(past.extended_capabilities().count(), 1);
    let zero = function_with_extended(0, &[(0x100, extended_header(1, 1, 0x200))]);
    assert_eq!(zero.extended_capabilities().count(), 1);
    // The last dword is a valid place for a header.
    let last = function_with_extended(
        0,
        &[(0x100, extended_header(1, 1, 0xffc)), (0xffc, extended_header(2, 1, 0))],
    );
    assert_eq!(last.extended_capabilities().count(), 2);
}

#[test]
fn a_given_function_has_no_extended_space() {
    let mut bus = Bus::new();
    bus.add(0, 0, &[(0x100, &le32(extended_header(1, 1, 0)))]);
    let config = Mmio::fake(Arc::new(bus), CONFIG_SIZE);
    let address = Address { segment: 1, bus: 0, device: 0, function: 0 };
    let given = Given { vendor: 0x1414, device: 0x00ba, ..Given::default() };
    let function = Function::probe_given(address, config, given).unwrap();
    assert_eq!(function.extended_capabilities().count(), 0);
    assert_eq!(function.find_extended_capability(1), None);
}

#[test]
fn attach_does_not_size_the_bars() {
    let mut bus = Bus::new();
    let base = bus.add(
        2,
        0,
        &[
            (0x00, &le16(0x1af4)),
            (0x04, &le16(0x6)),
            (0x10, &le32(0xfe00_0000)),
            (0x20, &le32(0xc001)),
        ],
    );
    bus.bar_masks.insert((base, 0x10), 0xffff_c000);
    let bus = Arc::new(bus);
    let window = Mmio::fake(bus.clone(), pci::BUS_SIZE);
    let address = Address { segment: 0, bus: 0, device: 2, function: 0 };
    let config = window.window(address.offset_in_bus(), CONFIG_SIZE).unwrap();
    let function = Function::attach(address, config).unwrap();
    assert_eq!(function.bar(0), None);
    assert_eq!(function.bar(4), None);
    assert_eq!(function.vendor_id(), 0x1af4);
    // Sizing writes all ones to a BAR with decoding off; nothing of the
    // kind happened.
    assert_eq!(bus.read(address.offset_in_bus() + 0x04, 2), 0x6);
    assert_eq!(function.read32(0x10), 0xfe00_0000);
    assert_eq!(function.bar_address(0), Some(0xfe00_0000));
    // No function there.
    let missing = Address { device: 9, ..address };
    let config = window.window(missing.offset_in_bus(), CONFIG_SIZE).unwrap();
    assert!(Function::attach(missing, config).is_none());
}

#[test]
fn bar_addresses_are_read_without_sizing() {
    let found = functions(&bus());
    let virtio = &found[0];
    // Bar 0 is I/O; BAR 4 is a 64-bit memory BAR whose upper half is BAR 5.
    assert_eq!(virtio.bar_address(0), None);
    assert_eq!(virtio.bar_address(4), Some(0x1_fe00_0000));
    assert_eq!(virtio.bar_address(1), Some(0));
    assert_eq!(virtio.bar_address(6), None);
    // A bridge has two BARs.
    let bridge = function_with_extended(1, &[]);
    assert_eq!(bridge.bar_address(1), Some(0));
    assert_eq!(bridge.bar_address(2), None);
}

#[test]
fn a_bridge_has_a_subordinate_bus() {
    let mut bus = Bus::new();
    bus.add(1, 0, &[(0x00, &le16(0x8086)), (0x0e, &[0x01]), (0x19, &[0x02]), (0x1a, &[0x05])]);
    bus.add(2, 0, &[(0x00, &le16(0x8086)), (0x1a, &[0x07])]);
    let window = Mmio::fake(Arc::new(bus), pci::BUS_SIZE);
    let mut found = Vec::new();
    pci::scan(0, 0, 0, &mut |_| Some(window.clone()), &mut |_| false, &mut |f, _| found.push(f));
    assert_eq!(found[0].secondary_bus(), Some(2));
    assert_eq!(found[0].subordinate_bus(), Some(5));
    assert_eq!(found[1].subordinate_bus(), None);
    assert_eq!(pci::SUBORDINATE_BUS, 0x1a);
    assert_eq!(pci::BRIDGE_CONTROL, 0x3e);
    assert_eq!(pci::BRIDGE_CONTROL_SERR, 0x2);
}

/// A port at 00:01.0 whose windows are `memory` (its register) and
/// `prefetchable` (its three), and a card with a function for each of
/// `cards`' lists of BARs: (index, flags, mask).
fn port_and_card(
    memory: u32,
    prefetchable: [u32; 3],
    cards: &[&[(usize, u32, u32)]],
) -> (Function, Vec<Function>) {
    let mut bus = Bus::new();
    let [low, first_high, last_high] = prefetchable.map(le32);
    let port = [
        (0x00, &le32(0x000c_1b36)[..]),
        (0x0e, &[1]),
        (0x20, &le32(memory)),
        (0x24, &low),
        (0x28, &first_high),
        (0x2c, &last_high),
    ];
    // Header type 1: no BAR masks, and the windows' registers keep what
    // is written.
    bus.add(1, 0, &port);
    for (function, bars) in cards.iter().enumerate() {
        let base = bus.add(2, function as u8, &[(0x00, &le32(0x0010_1b36))]);
        for &(index, flags, mask) in *bars {
            let register = 0x10 + 4 * index;
            let config = bus.config.get_mut().unwrap().get_mut(&base).unwrap();
            config[register..register + 4].copy_from_slice(&le32(flags));
            bus.bar_masks.insert((base, register), mask);
            if flags & 0x4 != 0 {
                bus.bar_masks.insert((base, register + 4), u32::MAX);
            }
        }
    }
    let window = Mmio::fake(Arc::new(bus), pci::BUS_SIZE);
    let at = |device, function| {
        let address = Address { segment: 0, bus: 0, device, function };
        let config = window.window(address.offset_in_bus(), CONFIG_SIZE).unwrap();
        Function::probe(address, config).unwrap()
    };
    (at(1, 0), (0..cards.len()).map(|function| at(2, function as u8)).collect())
}

/// The address of memory BAR `index`, as sized and as its register has it.
fn placed(function: &Function, index: usize) -> u64 {
    let Some(Bar::Memory { address, .. }) = function.bar(index) else { panic!("no memory BAR") };
    assert_eq!(function.bar_address(index), Some(address));
    address
}

#[test]
fn a_card_gets_addresses_in_the_windows_of_its_port() {
    // Memory 0xfe80_0000 to 0xfe9f_ffff, prefetchable 32 MiB at 256 GiB.
    let (port, mut card) = port_and_card(
        0xfe90_fe80,
        [0x01f1_0001, 0x40, 0x40],
        &[
            // An NVMe disk's: 16 KiB of 64-bit registers; and a small BAR.
            &[(0, 0x4, 0xffff_c000), (4, 0, 0xffff_f000)],
            // Prefetchable, 64-bit and then 32-bit; and an I/O BAR.
            &[(0, 0xc, 0xff00_0000), (2, 0x8, 0xfff0_0000), (3, 0x1, 0xffff_ffe1)],
        ],
    );
    card::place(&mut card, Windows::of(&port)).unwrap();
    // The largest first: 1 MiB, 16 KiB, 4 KiB in the memory window.
    assert_eq!(placed(&card[1], 2), 0xfe80_0000, "it holds no 64-bit address");
    assert_eq!(placed(&card[0], 0), 0xfe90_0000);
    assert_eq!(placed(&card[0], 4), 0xfe90_4000);
    assert_eq!(placed(&card[1], 0), 0x40_0000_0000);
    assert_eq!(card[1].read32(0x1c) & !0x3, 0, "an I/O BAR gets no address");
}

#[test]
fn bars_of_one_size_each_get_their_own_addresses() {
    let bars: &[(usize, u32, u32)] =
        &[(0, 0, 0xffff_0000), (1, 0, 0xffff_0000), (5, 0, 0xffff_0000)];
    let (port, mut card) = port_and_card(0xfe80_fe80, [0xfff0, 0, 0], &[bars, bars]);
    card::place(&mut card, Windows::of(&port)).unwrap();
    let mut all: Vec<u64> =
        card.iter().flat_map(|function| [0, 1, 5].map(|index| placed(function, index))).collect();
    all.sort_unstable();
    assert_eq!(all, (0..6).map(|n| 0xfe80_0000 + n * 0x1_0000).collect::<Vec<u64>>());
}

#[test]
fn a_card_too_large_for_its_port_is_refused() {
    let big: &[(usize, u32, u32)] = &[(0, 0, 0xffff_0000), (2, 0xc, 0xffc0_0000)];
    let (port, mut card) = port_and_card(0xfe80_fe80, [0xfff0, 0, 0], &[big]);
    let function = card[0].address();
    let refused = card::place(&mut card, Windows::of(&port));
    assert_eq!(refused, Err(NoRoom { function, bar: 2, size: 0x40_0000 }));
    // A port the firmware gave no window: first past last, or nothing.
    for shut in [0x0000_fff0, 0] {
        let (port, mut card) = port_and_card(shut, [shut, 0, 0], &[&[(0, 0, 0xffff_f000)]]);
        assert!(card::place(&mut card, Windows::of(&port)).is_err());
    }
}

#[test]
fn a_function_that_is_not_ready_does_not_answer() {
    let config = |vendor: u16| {
        let mut bytes = std::vec![0u8; CONFIG_SIZE];
        bytes[..2].copy_from_slice(&le16(vendor));
        Mmio::fake(Arc::new(Memory(Mutex::new(bytes))), CONFIG_SIZE)
    };
    assert!(Function::answers(&config(0x8086)));
    assert!(!Function::answers(&config(0xffff)) && !Function::answers(&config(0x0001)));
}

#[test]
fn settings_lost_in_a_reset_are_written_back() {
    let fresh = || {
        let mut bytes = std::vec![0u8; CONFIG_SIZE];
        bytes[..4].copy_from_slice(&le32(0x0010_1b36));
        bytes[0x06] = 1 << 4;
        bytes[0x08..0x0c].copy_from_slice(&le32(0x0108_0202));
        // The PCI Express capability, and AER.
        bytes[0x34] = 0x40;
        bytes[0x40] = 0x10;
        bytes[0x100..0x104].copy_from_slice(&le32(0x0002_0001));
        bytes
    };
    let memory = Arc::new(Memory(Mutex::new(fresh())));
    let address = Address { segment: 0, bus: 1, device: 0, function: 0 };
    let config = Mmio::fake(memory.clone(), CONFIG_SIZE);
    let function = Function::attach(address, config).unwrap();
    let settings: [(usize, u32); 6] = [
        (0x10, 0xfe80_0004),
        (0x14, 0x1),
        (0x48, 0x2817),
        (0x68, 0x9),
        (0x108, 0x10_0000),
        (0x114, 0x2000),
    ];
    for (at, value) in settings {
        function.write32(at, value);
    }
    function.set_command(0x406);
    let saved = function.save().unwrap();
    assert!(function.keeps(&saved));
    *memory.0.lock().unwrap() = fresh();
    assert!(!function.keeps(&saved));
    assert!(function.restore(&saved) && function.keeps(&saved));
    for (at, value) in settings {
        assert_eq!(function.read32(at), value, "{at:#x}");
    }
    assert_eq!(function.command(), 0x406);
    // Another card is there now, or none.
    memory.0.lock().unwrap()[2] = 0x11;
    assert!(!function.restore(&saved));
    memory.0.lock().unwrap().fill(0xff);
    assert!(!function.restore(&saved) && function.save().is_none());
}
