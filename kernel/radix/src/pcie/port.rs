// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The ports the kernel watches, and their interrupts.
//!
//! A root port, a root complex event collector or a switch's downstream
//! port may tell the kernel three things: of the errors below it
//! ([`super::aer`]), that it contained one ([`super::dpc`]), and that the
//! card in its slot came, went or was asked for ([`super::hotplug`]). It
//! gets one vector for all of them, through MSI-X or MSI; one with neither
//! keeps its interrupts off and is read every second.
//!
//! The interrupt handler reads and clears what the port's registers say
//! came, keeps it for the thread whose it is, and wakes that thread.

use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use radix_hal::Devices;
use radix_hw::pci::{Address, Function, Msi, MsiX, command};
use radix_hw::pcie::aer::{self as regs, root};
use radix_hw::pcie::{dpc, express, extended};
use radix_klog::debug;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::{Mutex, Once};

use super::hotplug::Socket;
use super::{EntryRef, aer, hotplug, osc};
use crate::Arch;
use crate::fs::disk;
use crate::sched;

/// How often a port without MSI or MSI-X is read, in nanoseconds.
pub(super) const POLL_NS: u64 = 1_000_000_000;
/// How long a link has to go down, and to come up, in nanoseconds.
pub(super) const LINK_NS: u64 = 1_000_000_000;
/// How long after a link comes up before the device below may be spoken to
/// (PCIe 6.0, 6.6.1), in nanoseconds.
pub(super) const READY_NS: u64 = 100_000_000;
/// How often something is looked at while it is waited for, in nanoseconds.
const LOOK_NS: u64 = 10_000_000;

/// A port the kernel watches.
pub(super) struct Port {
    /// Its function.
    pub(super) entry: EntryRef,
    /// Its AER capability's offset, when it receives error messages.
    pub(super) root: Option<usize>,
    /// Its DPC capability's offset, when it contains errors.
    pub(super) dpc: Option<usize>,
    /// Its slot, when the card in it may come and go.
    pub(super) slot: Option<Socket>,
    /// Held by the thread that resets, sets up or lets go of what is
    /// behind the port.
    pub(super) card: Mutex<()>,
    /// It has no interrupt, and is read every second.
    polled: AtomicBool,
    /// The Root Error Status bits received since the thread last looked.
    pub(super) pending: AtomicU32,
    /// The last Error Source Identification read with them.
    pub(super) sources: AtomicU32,
    /// Its DPC trigger has fired, and the thread has not handled it.
    pub(super) contained: AtomicBool,
}

static PORTS: Once<Vec<Port, Kmalloc>> = Once::new();

/// The ports the kernel watches.
pub(super) fn ports() -> &'static [Port] {
    PORTS.get().map_or(&[], |ports| ports.as_slice())
}

/// The downstream port at `address`, if the kernel watches it.
pub(super) fn at(address: Address) -> Option<&'static Port> {
    let mut downstream = ports().iter().filter(|port| port.entry.port.is_downstream());
    downstream.find(|port| port.entry.address() == address)
}

/// The port right above the function at `address`, if the kernel watches
/// it: a card is on the first bus behind its slot's.
pub(super) fn above(address: Address) -> Option<&'static Port> {
    ports().iter().find(|port| {
        port.entry.address().segment == address.segment
            && port.entry.port.is_downstream()
            && port.entry.below.is_some_and(|(first, _)| first == address.bus)
    })
}

/// Finds the ports to watch among `entries` and starts watching them.
/// Returns how many there are, or `None` without memory for them.
pub(super) fn start(entries: &[EntryRef]) -> Option<usize> {
    let mut ports = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    ports.try_reserve_exact(entries.len()).ok()?;
    for entry in entries {
        let downstream = entry.port.is_downstream();
        let root = entry.aer.as_ref().map(|(at, _)| *at);
        let root = root.filter(|_| entry.native() && entry.port.is_root());
        let contains = entry.native() && downstream && entry.control & osc::DPC != 0;
        let dpc = contains.then(|| entry.function.find_extended_capability(extended::DPC));
        let slot = Socket::of(entry);
        if root.is_none() && dpc.flatten().is_none() && slot.is_none() {
            continue;
        }
        let _ = ports.push_within_capacity(Port {
            entry: entry.clone(),
            root,
            dpc: dpc.flatten(),
            slot,
            card: Mutex::new(()),
            polled: AtomicBool::new(true),
            pending: AtomicU32::new(0),
            sources: AtomicU32::new(0),
            contained: AtomicBool::new(false),
        });
    }
    let ports = PORTS.set(ports).ok()?;
    for (index, port) in ports.iter().enumerate() {
        disk::set_driver(port.entry.address(), super::DRIVER);
        port.watch(index);
    }
    Some(ports.len())
}

/// Gives `function` (port number `index`) one vector for its interrupt
/// `messages`: MSI-X's entries of those numbers, or MSI's one message.
/// Returns the vector, or `None` when it has neither or none is free.
fn interrupt(function: &Function, index: usize, messages: &[u8]) -> Option<u32> {
    let source = function.address();
    let on = |function: &Function| {
        function.set_command(function.command() | command::BUS_MASTER | command::INTX_DISABLE);
    };
    if let Some(msix) = MsiX::find(function)
        && messages.iter().all(|&message| u16::from(message) < msix.entries())
        && let (bar, offset) = msix.table_location()
        && let Some(base) = function.bar_address(bar).filter(|&base| base != 0)
        && function.command() & command::MEMORY != 0
        && let Some(table) = <Arch as Devices>::map_device(base + offset, msix.table_len())
    {
        let (vector, message) = <Arch as Devices>::allocate_interrupt(source, on_interrupt, index)?;
        on(function);
        msix.enable_masked(function);
        for &entry in messages {
            msix.set_entry(&table, u16::from(entry), message);
        }
        msix.unmask_all(function);
        return Some(vector);
    }
    let msi = Msi::find(function)?;
    let (vector, message) = <Arch as Devices>::allocate_interrupt(source, on_interrupt, index)?;
    on(function);
    msi.enable(function, message);
    Some(vector)
}

/// Port `index`'s interrupt.
fn on_interrupt(index: usize) {
    let Some(port) = ports().get(index) else { return };
    if port.collect() {
        aer::wake();
    }
    if port.slot.as_ref().is_some_and(|slot| slot.collect(&port.entry.function)) {
        hotplug::wake();
    }
}

impl Port {
    /// Starts watching the port, number `index`: its messages go to the
    /// kernel, through its interrupt if it gets one.
    fn watch(&self, index: usize) {
        let entry = &self.entry;
        let function = &entry.function;
        let mut messages = [0u8; 3];
        let mut count = 0;
        if let Some(aer) = self.root {
            // The firmware no longer hears of them as system errors.
            let control = entry.express + express::ROOT_CONTROL;
            function.write16(control, function.read16(control) & !express::SYSTEM_ERRORS);
            let status = function.read32(aer + regs::ROOT_STATUS);
            function.write32(aer + regs::ROOT_STATUS, status & root::RECEIVED);
            messages[count] = root::interrupt_message(status);
            count += 1;
        }
        if let Some(at) = self.dpc {
            messages[count] = dpc::interrupt_message(function.read16(at + dpc::CAPABILITY));
            count += 1;
        }
        if self.slot.is_some() {
            let capabilities = function.read16(entry.express + express::CAPABILITIES);
            messages[count] = express::interrupt_message(capabilities);
            count += 1;
        }
        let vector = interrupt(function, index, &messages[..count]);
        // Before the threads start, which read it.
        self.polled.store(vector.is_none(), Ordering::Release);
        match vector {
            Some(vector) => debug!("PCIe: {} interrupts at vector {vector:#x}", entry.address()),
            None => debug!("PCIe: {} has no interrupt; it is read every second", entry.address()),
        }
        // The interrupts go on only with a vector for them: a polled port's
        // would be its legacy INTx, which nothing here handles and which
        // may share a line with a driver's.
        if let Some(aer) = self.root {
            let command = aer + regs::ROOT_COMMAND;
            let enables = function.read32(command);
            let enables = if vector.is_some() {
                enables | regs::ROOT_COMMAND_ALL
            } else {
                enables & !regs::ROOT_COMMAND_ALL
            };
            function.write32(command, enables);
        }
        if let Some(at) = self.dpc {
            let status = function.read16(at + dpc::STATUS);
            if status != u16::MAX && status & dpc::INTERRUPT != 0 {
                function.write16(at + dpc::STATUS, dpc::INTERRUPT);
            }
            if status != u16::MAX && status & dpc::TRIGGERED != 0 {
                self.contained.store(true, Ordering::Release);
            }
            let control = at + dpc::CONTROL;
            let mut wanted = dpc::control_for_fatal(function.read16(control));
            if vector.is_none() {
                wanted &= !dpc::INTERRUPT_ENABLE;
            }
            function.write16(control, wanted);
        }
        if let Some(slot) = &self.slot {
            slot.watch(function, vector.is_some());
        }
    }

    /// Whether it has no interrupt, and is read every second.
    pub(super) fn polled(&self) -> bool {
        self.polled.load(Ordering::Acquire)
    }

    /// Whether it hears of errors: it receives their messages, or contains
    /// them.
    pub(super) fn hears_errors(&self) -> bool {
        self.root.is_some() || self.dpc.is_some()
    }

    /// Takes what the port's error registers say came, and clears it so
    /// that the port can interrupt again; returns whether the thread has
    /// work. From its interrupt handler, or the thread for a polled port.
    pub(super) fn collect(&self) -> bool {
        let function = &self.entry.function;
        let mut work = false;
        if let Some(aer) = self.root {
            let status = function.read32(aer + regs::ROOT_STATUS);
            let received = status & root::RECEIVED;
            // All ones: the port has gone.
            if status != u32::MAX && received != 0 {
                let sources = function.read32(aer + regs::ERROR_SOURCE);
                function.write32(aer + regs::ROOT_STATUS, received);
                self.sources.store(sources, Ordering::Relaxed);
                self.pending.fetch_or(received, Ordering::AcqRel);
                // As Linux counts them for its aer_rootport_total_err_*.
                let received_by = &self.entry.received;
                if received & root::CORRECTABLE != 0 {
                    received_by[0].fetch_add(1, Ordering::Relaxed);
                }
                if received & root::UNCORRECTABLE != 0 {
                    let fatal = received & root::FATAL_RECEIVED != 0;
                    received_by[if fatal { 2 } else { 1 }].fetch_add(1, Ordering::Relaxed);
                }
                work = true;
            }
        }
        if let Some(at) = self.dpc {
            let status = function.read16(at + dpc::STATUS);
            if status != u16::MAX {
                if status & dpc::INTERRUPT != 0 {
                    function.write16(at + dpc::STATUS, dpc::INTERRUPT);
                }
                if status & dpc::TRIGGERED != 0 {
                    self.contained.store(true, Ordering::Release);
                    work = true;
                }
            }
        }
        work
    }

    /// Whether the port holds its link down after an error, until the
    /// `pcie-aer` thread lets it train again.
    pub(super) fn is_containing(&self) -> bool {
        let Some(at) = self.dpc else { return false };
        let status = self.entry.function.read16(at + dpc::STATUS);
        status != u16::MAX && status & dpc::TRIGGERED != 0
    }

    /// Whether its link is up; `None` for a port that cannot say (no Data
    /// Link Layer Link Active reporting, which ports with DPC or a
    /// hot-plug slot must have).
    pub(super) fn link_up(&self) -> Option<bool> {
        let (function, express) = (&self.entry.function, self.entry.express);
        let capabilities = function.read32(express + express::LINK_CAPABILITIES);
        if capabilities & express::LINK_ACTIVE_REPORTING == 0 {
            return None;
        }
        let status = function.read16(express + express::LINK_STATUS);
        Some(status != u16::MAX && status & express::LINK_ACTIVE != 0)
    }

    /// Waits up to [`LINK_NS`] for its link to be `up` or down; returns
    /// whether it is. A port that cannot say is given the time and taken to
    /// be.
    pub(super) fn wait_for_link(&self, up: bool) -> bool {
        if self.link_up().is_none() {
            sched::sleep_ns(if up { LINK_NS } else { READY_NS });
            return true;
        }
        wait(|| self.link_up() != Some(up), LINK_NS)
    }

    /// Resets what is behind the port through its link: a hot reset, by
    /// the bridge control register's Secondary Bus Reset. The port's
    /// `card` is to be held. Returns whether the link came up again; the
    /// device may be spoken to then.
    pub(super) fn reset_link(&self) -> bool {
        use radix_hw::pci::{BRIDGE_CONTROL, BRIDGE_CONTROL_RESET};
        let function = &self.entry.function;
        let control = function.read16(BRIDGE_CONTROL);
        function.write16(BRIDGE_CONTROL, control | BRIDGE_CONTROL_RESET);
        // Two milliseconds, as Linux has it: twice what the specification
        // asks for.
        sched::sleep_ns(2_000_000);
        function.write16(BRIDGE_CONTROL, control & !BRIDGE_CONTROL_RESET);
        let up = self.wait_for_link(true);
        sched::sleep_ns(READY_NS);
        up
    }
}

/// Waits up to `ns` for `pending` to be false; returns whether it is.
pub(super) fn wait(pending: impl Fn() -> bool, ns: u64) -> bool {
    let deadline = sched::now_ns().saturating_add(ns);
    while pending() {
        if sched::now_ns() >= deadline {
            return false;
        }
        sched::sleep_ns(LOOK_NS);
    }
    true
}
