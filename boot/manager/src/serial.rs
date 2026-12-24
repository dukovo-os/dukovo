// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The serial ports the menu also shows on (design 3.6.7).
//!
//! `boot_manager::ports::wanted` says which ports; this module finds each:
//! `comN` is the 16550 at its legacy I/O port, reached through a PCI root
//! bridge's I/O space; `pci,BB:DD.F` is the PCI UART at that place, reached
//! through its PCI I/O protocol at BAR 0; the SPCR port is where ACPI's SPCR
//! table says. A port that does not answer its scratch register is passed
//! over without a word. A port the firmware's `ConOut` already writes to
//! (an ACPI `PNP0501` node with the port's number, or the PCI node of the
//! device) is *mirrored*: the text menu writes its lines to `ConOut`,
//! which shows them there, so it is not drawn on here, since each line
//! would then show twice. The graphical menu writes nothing to `ConOut`,
//! so it draws on a mirrored port itself ([`Ports::draw_on_mirrored`]).
//! A mirrored port keeps the speed the firmware set, and its keys come
//! through the firmware's keyboard, which reads them before this module
//! could. It counts as answered for the memory test's console flag.
//!
//! A port is programmed as the kernel's UART driver does
//! (`kernel/drivers/uart/src/lib.rs`): interrupts off, the divisor of its
//! speed, 8N1, FIFOs on, DTR and RTS raised. The menu is drawn on a port
//! with cursor moves, and its keys come from polling the receiver; a lone
//! ESC is Esc after 50 ms (`boot_manager::keys`). If a port shows nothing,
//! check that `serial.env` names it; a mirrored port shows the text menu
//! through `ConOut` and the graphical one from here.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;

use boot_manager::keys::Decoder;
use boot_manager::menu::Key;
use boot_manager::ports::{self, COM_BASES, PortName, Spcr, Wanted};
use boot_manager::text::{Frame, Line};
use efiapi::devpath::{DevicePath, Node, PNP0501};
use efiapi::pci::{self, Device, RootBridge};
use efiapi::{Firmware, acpi};

/// The 16550's registers, as offsets from its base.
mod register {
    pub const DATA: u16 = 0;
    pub const INTERRUPTS: u16 = 1;
    pub const IDENTIFY: u16 = 2;
    pub const FIFO: u16 = 2;
    pub const LINE: u16 = 3;
    pub const MODEM: u16 = 4;
    pub const STATUS: u16 = 5;
    pub const SCRATCH: u16 = 7;
}

const LINE_DLAB: u8 = 1 << 7;
const LINE_8N1: u8 = 0x03;
const FIFO_ON: u8 = 0xC7;
const IDENTIFY_FIFOS: u8 = 0xC0;
const MODEM_DTR_RTS: u8 = 0x03;
const STATUS_DATA_READY: u8 = 1 << 0;
const STATUS_TX_EMPTY: u8 = 1 << 5;
/// What a register reads as when nothing answers.
const GONE: u8 = 0xFF;
/// The bytes the transmitter takes at once with its FIFOs on.
const FIFO_BYTES: usize = 16;
/// How many times a full transmitter is looked at before the port is given
/// up as not draining (a cable that is not there does not stop a 16550, but
/// a port of another kind may).
const SPIN_LIMIT: u32 = 200_000;
/// The bytes one poll takes from the receiver.
const POLL_BYTES: usize = 32;

/// Where a port's registers are reached.
enum Registers<'fw> {
    /// An I/O port at `base`, through the root bridge `bridge`.
    Legacy { bridges: Rc<Vec<RootBridge<'fw>>>, bridge: usize, base: u16 },
    /// BAR 0 of a PCI device, in I/O space or in memory.
    Pci { device: Device<'fw>, io: bool },
}

impl Registers<'_> {
    fn read(&self, offset: u16) -> u8 {
        match self {
            Registers::Legacy { bridges, bridge, base } => {
                bridges[*bridge].io_read(base + offset).unwrap_or(GONE)
            }
            Registers::Pci { device, io: true } => {
                device.io_read(0, u64::from(offset)).unwrap_or(GONE)
            }
            Registers::Pci { device, io: false } => {
                device.mem_read(0, u64::from(offset)).unwrap_or(GONE)
            }
        }
    }

    fn write(&self, offset: u16, value: u8) {
        // A register that cannot be written leaves the port as it was, which
        // the next read of its status shows; there is nothing else to do.
        let _ = match self {
            Registers::Legacy { bridges, bridge, base } => {
                bridges[*bridge].io_write(base + offset, value)
            }
            Registers::Pci { device, io: true } => device.io_write(0, u64::from(offset), value),
            Registers::Pci { device, io: false } => device.mem_write(0, u64::from(offset), value),
        };
    }
}

/// A serial port the menu is on.
pub struct Port<'fw> {
    registers: Registers<'fw>,
    decoder: Decoder,
    fifo: bool,
    dead: bool,
    /// Whether the firmware's `ConOut` writes to it too.
    mirrored: bool,
    /// The rows last drawn, to draw only those that change.
    shown: Vec<Line>,
}

impl Port<'_> {
    /// Looks for the scratch register to answer, as the kernel's driver
    /// does before it takes a port.
    fn answers(&self) -> bool {
        [0x5A, 0xA5].into_iter().all(|pattern| {
            self.registers.write(register::SCRATCH, pattern);
            self.registers.read(register::SCRATCH) == pattern
        })
    }

    fn program(&mut self, divisor: u16) {
        let [low, high] = divisor.to_le_bytes();
        self.registers.write(register::INTERRUPTS, 0);
        self.registers.write(register::LINE, LINE_DLAB);
        self.registers.write(register::DATA, low);
        self.registers.write(register::INTERRUPTS, high);
        self.registers.write(register::LINE, LINE_8N1);
        self.registers.write(register::FIFO, FIFO_ON);
        if self.registers.read(register::IDENTIFY) & IDENTIFY_FIFOS == IDENTIFY_FIFOS {
            self.fifo = true;
        } else {
            // An 8250 or 16450 has none; a 16550's do not work.
            self.registers.write(register::FIFO, 0);
        }
        self.registers.write(register::MODEM, MODEM_DTR_RTS);
    }

    /// Sends `bytes`, a few at a time as the transmitter empties. A port
    /// whose transmitter does not empty is given up.
    fn send(&mut self, bytes: &[u8]) {
        let step = if self.fifo { FIFO_BYTES } else { 1 };
        for piece in bytes.chunks(step) {
            let mut spins = 0;
            while self.registers.read(register::STATUS) & STATUS_TX_EMPTY == 0 {
                spins += 1;
                if self.dead || spins > SPIN_LIMIT {
                    self.dead = true;
                    return;
                }
            }
            for &byte in piece {
                self.registers.write(register::DATA, byte);
            }
        }
    }

    /// Draws `frame`, from the top after `clear`, else only the rows that
    /// differ from the last one.
    pub fn show(&mut self, frame: &Frame, clear: bool) {
        let mut out = Vec::new();
        if clear {
            out.extend_from_slice(b"\x1b[0m\x1b[2J");
            self.shown.clear();
        }
        let rows = frame.lines.len().max(self.shown.len());
        for row in 0..rows {
            let line = frame.lines.get(row);
            if line == self.shown.get(row) {
                continue;
            }
            out.extend_from_slice(alloc::format!("\x1b[{};1H", row + 1).as_bytes());
            match line {
                Some(line) if line.chosen => {
                    out.extend_from_slice(b"\x1b[7m");
                    out.extend_from_slice(line.text.as_bytes());
                    out.extend_from_slice(b"\x1b[0m");
                }
                Some(line) => out.extend_from_slice(line.text.as_bytes()),
                None => {}
            }
            out.extend_from_slice(b"\x1b[K");
        }
        match frame.cursor {
            Some((row, column)) => {
                out.extend_from_slice(
                    alloc::format!("\x1b[{};{}H\x1b[?25h", row + 1, column + 1).as_bytes(),
                );
            }
            None => out.extend_from_slice(b"\x1b[?25l"),
        }
        self.send(&out);
        self.shown.clone_from(&frame.lines);
    }

    /// Writes `text` on the line `row`, below the frame, as a note.
    pub fn note(&mut self, row: usize, text: &str) {
        let line = alloc::format!("\x1b[{};1H{text}\x1b[K", row + 1);
        self.send(line.as_bytes());
    }
}

/// The serial ports the menu runs on.
pub struct Ports<'fw> {
    ports: Vec<Port<'fw>>,
    answered: Vec<Wanted>,
    /// Whether the menu is drawn on the mirrored ports too: the graphical
    /// menu's, which `ConOut` does not carry.
    mirrored_drawn: bool,
    /// What could not be said on a screen: ports that did not answer.
    pub problems: Vec<String>,
}

/// Where a wanted port is, before it is opened.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Io(u16),
    Pci { bus: u8, device: u8, function: u8 },
}

impl<'fw> Ports<'fw> {
    /// Opens `wanted`, leaving out the ports `console` (the path of
    /// `ConOut`) names.
    pub fn open(
        firmware: &'fw Firmware,
        wanted: &[Wanted],
        console: Option<&DevicePath>,
    ) -> Ports<'fw> {
        let bridges = Rc::new(pci::root_bridges(firmware).unwrap_or_default());
        let mut devices = pci::devices(firmware).unwrap_or_default();
        let mut ports = Ports {
            ports: Vec::new(),
            answered: Vec::new(),
            mirrored_drawn: false,
            problems: Vec::new(),
        };
        let mut opened: Vec<Place> = Vec::new();
        let table = acpi::table(firmware, b"SPCR").and_then(|bytes| Spcr::parse(&bytes));
        for want in wanted {
            let (place, speed) = match (want.name, table) {
                (PortName::Com(number), _) => {
                    (Place::Io(COM_BASES[usize::from(number)]), want.speed)
                }
                (PortName::Pci { bus, device, function }, _) => {
                    (Place::Pci { bus, device, function }, want.speed)
                }
                (PortName::Spcr, Some(spcr)) => match (spcr.io_port, spcr.pci) {
                    (Some(base), _) => (Place::Io(base), spcr.speed),
                    (None, Some((bus, device, function))) => {
                        (Place::Pci { bus, device, function }, spcr.speed)
                    }
                    (None, None) => continue,
                },
                (PortName::Spcr, None) => continue,
            };
            if opened.contains(&place) {
                continue;
            }
            let Some(registers) = reach(&bridges, &mut devices, place) else {
                continue;
            };
            let mut port = Port {
                registers,
                decoder: Decoder::new(),
                fifo: false,
                dead: false,
                mirrored: false,
                shown: Vec::new(),
            };
            if !port.answers() {
                continue;
            }
            opened.push(place);
            ports.answered.push(Wanted { name: want.name, speed });
            if console.is_some_and(|path| names(path, place)) {
                // The firmware set its speed, and writes to it at that.
                port.mirrored = true;
                ports.ports.push(port);
                continue;
            }
            match ports::divisor(speed) {
                Some(divisor) => port.program(divisor),
                None => {
                    ports.problems.push(alloc::format!(
                        "serial: {} cannot run at {speed} baud",
                        want.name.label()
                    ));
                    continue;
                }
            }
            ports.ports.push(port);
        }
        ports
    }

    /// The ports that answered, in the menu's order, driven here or not.
    pub fn answered(&self) -> &[Wanted] {
        &self.answered
    }

    /// Writes `line` to the log each port keeps, those `ConOut` writes to
    /// among them, outside any frame of the menu.
    pub fn log(&mut self, line: &str) {
        for port in self.ports.iter_mut().filter(|port| !port.dead) {
            port.send(line.as_bytes());
            port.send(b"\r\n");
        }
    }

    /// Draws the menu on the mirrored ports too, as the graphical menu
    /// must: it writes nothing to `ConOut`.
    pub fn draw_on_mirrored(&mut self) {
        self.mirrored_drawn = true;
    }

    /// The ports the menu is drawn on.
    pub fn each(&mut self) -> impl Iterator<Item = &mut Port<'fw>> {
        let mirrored_drawn = self.mirrored_drawn;
        self.ports.iter_mut().filter(move |port| !port.dead && (mirrored_drawn || !port.mirrored))
    }

    /// Reads what the ports received since the last call and passes each key
    /// to `out`; `elapsed_ms` is the time since then, for a lone ESC.
    pub fn poll(&mut self, elapsed_ms: u32, out: &mut impl FnMut(Key)) {
        // A mirrored port's keys are the firmware keyboard's.
        for port in self.ports.iter_mut().filter(|port| !port.dead && !port.mirrored) {
            for _ in 0..POLL_BYTES {
                if port.registers.read(register::STATUS) & STATUS_DATA_READY == 0
                    || port.registers.read(register::STATUS) == GONE
                {
                    break;
                }
                let byte = port.registers.read(register::DATA);
                port.decoder.feed(byte, out);
            }
            port.decoder.tick(elapsed_ms, out);
        }
    }
}

/// The registers at `place`, if the firmware has a way to reach them.
fn reach<'fw>(
    bridges: &Rc<Vec<RootBridge<'fw>>>,
    devices: &mut Vec<Device<'fw>>,
    place: Place,
) -> Option<Registers<'fw>> {
    match place {
        Place::Io(base) => {
            let bridge = bridges
                .iter()
                .position(|bridge| bridge.io_read(base + register::SCRATCH).is_ok())?;
            Some(Registers::Legacy { bridges: Rc::clone(bridges), bridge, base })
        }
        Place::Pci { bus, device, function } => {
            let index = devices.iter().position(|candidate| {
                candidate.location().is_ok_and(|at| {
                    (at.segment, at.bus, at.device, at.function)
                        == (0, usize::from(bus), usize::from(device), usize::from(function))
                })
            })?;
            let device = devices.swap_remove(index);
            // A BAR of the other kind than the call asks for answers
            // unsupported, so the kind is found by trying.
            let io = device.io_read(0, u64::from(register::SCRATCH)).is_ok();
            let memory = io || device.mem_read(0, u64::from(register::SCRATCH)).is_ok();
            memory.then_some(Registers::Pci { device, io })
        }
    }
}

/// Whether the console's path names the port at `place`. `ConOut` lists
/// each device it writes to as an instance of the path; an instance names a
/// legacy port by an ACPI `PNP0501` node with the port's number, and a PCI
/// UART by its lone PCI node followed by a UART node, on bus 0 (a device
/// behind a bridge has a bus the path does not give).
fn names(console: &DevicePath, place: Place) -> bool {
    let mut instances = Vec::new();
    let mut instance = Vec::new();
    for node in console.nodes() {
        if node.kind == END_OF_PATH {
            instances.push(core::mem::take(&mut instance));
        } else {
            instance.push(node);
        }
    }
    instances.push(instance);
    instances.iter().any(|nodes| instance_names(nodes, place))
}

/// The device path node type that ends an instance.
const END_OF_PATH: u8 = 0x7F;

/// The messaging node type, and the subtype of a UART's node.
const MESSAGING: u8 = 3;
const UART: u8 = 14;

fn instance_names(nodes: &[Node<'_>], place: Place) -> bool {
    match place {
        Place::Io(base) => {
            let Some(number) = COM_BASES.iter().position(|&known| known == base) else {
                return false;
            };
            nodes.iter().filter_map(Node::acpi).any(|acpi| {
                acpi.hid == PNP0501 && usize::try_from(acpi.uid).is_ok_and(|uid| uid == number)
            })
        }
        Place::Pci { bus, device, function } => {
            let pci: Vec<_> = nodes.iter().filter_map(Node::pci).collect();
            let uart = nodes.iter().any(|node| node.kind == MESSAGING && node.subtype == UART);
            bus == 0
                && uart
                && pci.len() == 1
                && (pci[0].device, pci[0].function) == (device, function)
        }
    }
}
