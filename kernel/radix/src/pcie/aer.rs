// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Native AER (PCIe 6.0, 6.2 and 7.8.4): the kernel's own handling of the
//! errors below the root ports whose host bridge gave it AER.
//!
//! [`start`] turns on each such function's error reporting (device
//! control's four enables), has each bridge pass the error messages from
//! below it on (bridge control's SERR enable, which Linux sets too), and
//! clears what the firmware's start left logged. Each root port and root
//! complex event collector with an AER capability stops turning the
//! messages into system errors for the firmware (root control) and
//! interrupts instead (Root Error Command), through MSI-X or MSI; one with
//! neither keeps its interrupts off and is read every second.
//!
//! The interrupt handler reads and clears the port's Root Error Status,
//! keeps it and the Error Source Identification for the `pcie-aer`
//! thread, counts the messages, and wakes the thread. The thread reads
//! the function the source names, and every function below the port, as
//! messages that came while it was busy name only the first: each
//! function's unmasked status says what it had, its severity register
//! which uncorrectable ones were fatal, and the header log the TLP of the
//! first. Each error is recorded in `/kernel/ras`, counted for the
//! function's files, logged (within the record's limit), and its status
//! cleared. A corrected one needs nothing more; after a non-fatal one the
//! driver carries on; a fatal one marks the function failed, until
//! [`super::recover`] has reset it and its driver has set it up again.
//! Containment by the port, where it has DPC, is [`super::dpc`]'s.

use core::fmt;
use core::sync::atomic::Ordering;

use radix_hw::pci::{BRIDGE_CONTROL, BRIDGE_CONTROL_SERR};
use radix_hw::pcie::aer::{self as regs, Names, root};
use radix_hw::pcie::{PortType, express};
use radix_klog::{debug, error, info, warn};
use radix_mca::record::{Kind, Log, Severity, Source};
use radix_sync::Once;

use super::port::{self, Port};
use super::{Entry, EntryRef, entry, recover, requester};
use crate::ras::{self, Report};
use crate::sched::{self, Options, Policy, ThreadRef};

static THREAD: Once<ThreadRef> = Once::new();

/// Wakes the thread, for what a port's interrupt handler collected.
pub(super) fn wake() {
    if let Some(thread) = THREAD.get() {
        sched::wake(thread);
    }
}

/// Starts the thread that reads the errors below the ports watched, of
/// which `entries` are the functions.
pub(super) fn start(entries: &[EntryRef]) {
    let hearing = || port::ports().iter().filter(|port| port.hears_errors());
    if hearing().next().is_none() {
        if entries.iter().any(|entry| entry.native()) {
            info!("PCIe: the kernel handles PCIe errors, but no root port reports them");
        }
        return;
    }
    let roots = hearing().filter(|port| port.root.is_some()).count();
    let contained = hearing().filter(|port| port.dpc.is_some()).count();
    let functions = entries
        .iter()
        .filter(|entry| entry.native() && !entry.port.is_root())
        .filter(|entry| hearing().any(|port| port.root.is_some() && reports_to(entry, &port.entry)))
        .count();
    let options = Options::new().policy(Policy::Fair { nice: -5 });
    if let Err(err) = sched::spawn("pcie-aer", run, 0, options) {
        error!("PCIe: could not start the thread `pcie-aer`: {err}; PCIe errors are not read");
        return;
    }
    info!(
        "PCIe: AER watches {roots} root port{}, {contained} with DPC, and {functions} function{} \
         below {}",
        if roots == 1 { "" } else { "s" },
        if functions == 1 { "" } else { "s" },
        if roots == 1 { "it" } else { "them" },
    );
}

/// Turns on `entry`'s error reporting, and clears the errors logged
/// before the kernel watched (the firmware's start leaves some, as link
/// training's receiver errors). A bridge passes the messages from below
/// it on.
pub(super) fn enable_reporting(entry: &Entry) {
    let function = &entry.function;
    if let Some((aer, _)) = entry.aer {
        let correctable = function.read32(aer + regs::CORRECTABLE_STATUS);
        let uncorrectable = function.read32(aer + regs::UNCORRECTABLE_STATUS);
        if correctable != u32::MAX && uncorrectable != u32::MAX {
            if correctable | uncorrectable != 0 {
                debug!(
                    "PCIe: {} had errors logged before the kernel watched: corrected {}; \
                     uncorrected {}",
                    entry.address(),
                    Names { bits: correctable, correctable: true },
                    Names { bits: uncorrectable, correctable: false },
                );
            }
            function.write32(aer + regs::CORRECTABLE_STATUS, correctable);
            function.write32(aer + regs::UNCORRECTABLE_STATUS, uncorrectable);
        }
    }
    let status = entry.express + express::DEVICE_STATUS;
    function.write16(status, express::DEVICE_STATUS_ERRORS);
    let control = entry.express + express::DEVICE_CONTROL;
    function.write16(control, function.read16(control) | express::REPORTING);
    if entry.below.is_some() {
        let bridge = function.read16(BRIDGE_CONTROL);
        if bridge & BRIDGE_CONTROL_SERR == 0 {
            function.write16(BRIDGE_CONTROL, bridge | BRIDGE_CONTROL_SERR);
        }
    }
}

/// The `pcie-aer` thread: handles what the ports' interrupts collect, and
/// reads the polled ports every second.
fn run(_: usize) {
    if let Some(me) = sched::current() {
        let _ = THREAD.set(me);
    }
    let ports = || port::ports().iter().filter(|port| port.hears_errors());
    let polled = ports().any(Port::polled);
    loop {
        for port in ports() {
            if port.polled() {
                port.collect();
            }
            if port.contained.swap(false, Ordering::AcqRel) {
                super::dpc::contain(port);
            }
            service(port);
        }
        let wait = if polled { port::POLL_NS } else { 3_600_000_000_000 };
        sched::block_until(sched::now_ns().saturating_add(wait), "pcie-aer");
    }
}

/// Handles the error messages `port` collected.
fn service(port: &Port) {
    let status = port.pending.swap(0, Ordering::AcqRel);
    if status == 0 {
        return;
    }
    let sources = port.sources.load(Ordering::Relaxed);
    let segment = port.entry.address().segment;
    if status & root::CORRECTABLE != 0 {
        let source = requester(segment, sources as u16);
        each_below(port, source, &mut |entry| corrected(entry, &port.entry), "a corrected");
    }
    if status & root::UNCORRECTABLE != 0 {
        let source = requester(segment, (sources >> 16) as u16);
        let handle = &mut |entry: &EntryRef| {
            let had = uncorrected(entry, &port.entry);
            // One that failed before, and was not brought back then, is
            // left alone when another function reports an error.
            if had == Some(Severity::Fatal) {
                recover::after_fatal(entry);
            }
            had.is_some()
        };
        each_below(port, source, handle, "an uncorrected");
    }
}

/// Runs `handle` on the function `source` names, then on every other
/// function the kernel handles below `port` (and the port itself), as a
/// message that came while the thread was busy names only the first;
/// says so when none had anything to tell.
fn each_below(
    port: &Port,
    source: radix_hw::pci::Address,
    handle: &mut dyn FnMut(&EntryRef) -> bool,
    kind: &str,
) {
    let mut told = false;
    let named = entry(source).filter(|entry| entry.native());
    if let Some(named) = &named {
        told |= handle(named);
    }
    let here = &port.entry;
    let is_named =
        |entry: &Entry| named.as_ref().is_some_and(|named| named.address() == entry.address());
    let others = super::entries(|entry| {
        let mine = entry.address() == here.address() || reports_to(entry, here);
        entry.native() && mine && !is_named(entry)
    });
    for entry in &others {
        told |= handle(entry);
    }
    // An error that came just as the message before was handled is read with
    // that one, and its own message finds nothing: in a flood of errors that
    // is most messages.
    if !told && may_say(here.address()) {
        match &named {
            Some(named) if named.aer.is_none() => warn!(
                "PCIe: {source} ({:04x}:{:04x}) sent {kind} error message, but has no AER \
                 capability to say what it was; via {}",
                named.ids.0,
                named.ids.1,
                here.address()
            ),
            _ => warn!(
                "PCIe: {} received {kind} error message from {source}, and no function below it \
                 says what it was",
                here.address()
            ),
        }
    }
}

/// Whether `entry`'s error messages reach `port`: it is on a bus below a
/// root port, or it is one of the root complex's own functions on an
/// event collector's bus (the collector's association capability is not
/// read).
fn reports_to(entry: &Entry, port: &Entry) -> bool {
    entry.is_below(port)
        || (port.port == PortType::EventCollector
            && entry.port == PortType::Integrated
            && entry.address().segment == port.address().segment
            && entry.address().bus == port.address().bus)
}

/// What a corrected error was, for the log and the record.
struct Corrected {
    /// The unmasked correctable status.
    bits: u32,
    /// The non-fatal uncorrectable errors it reported as advisory.
    advisory: u32,
}

impl fmt::Display for Corrected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "corrected error: {}", Names { bits: self.bits, correctable: true })?;
        if self.advisory != 0 {
            write!(f, " (advisory: {})", Names { bits: self.advisory, correctable: false })?;
        }
        Ok(())
    }
}

/// What an uncorrected error was, for the log and the record.
struct Uncorrected {
    /// The unmasked uncorrectable status bits of one severity.
    bits: u32,
    /// Whether they are fatal.
    fatal: bool,
    /// The first error's bit, when it is one of them and not alone.
    first: Option<u8>,
    /// The TLP of the first error, when the function logged it.
    header: Option<[u32; 4]>,
}

impl fmt::Display for Uncorrected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = if self.fatal { "fatal" } else { "non-fatal" };
        write!(
            f,
            "uncorrected {severity} error: {}",
            Names { bits: self.bits, correctable: false }
        )?;
        if let Some(first) = self.first {
            write!(f, " (first {})", Names { bits: 1 << first, correctable: false })?;
        }
        if let Some([a, b, c, d]) = self.header {
            write!(f, "; header {a:08x} {b:08x} {c:08x} {d:08x}")?;
        }
        Ok(())
    }
}

/// Handles `entry`'s corrected errors, if it has any; returns whether it
/// had.
fn corrected(entry: &Entry, via: &Entry) -> bool {
    let Some((aer, counters)) = entry.aer.as_ref() else { return false };
    let function = &entry.function;
    let status = function.read32(aer + regs::CORRECTABLE_STATUS);
    let bits = status & !function.read32(aer + regs::CORRECTABLE_MASK) & 0xffff;
    if status == u32::MAX || bits == 0 {
        return false;
    }
    function.write32(aer + regs::CORRECTABLE_STATUS, bits);
    // Advisory Non-Fatal: an uncorrectable error of non-fatal severity the
    // function reported as correctable (PCIe 6.0, 6.2.3.2.4); its
    // uncorrectable status bit is cleared with it.
    let mut advisory = 0;
    if bits & ADVISORY != 0 {
        let uncorrectable = function.read32(aer + regs::UNCORRECTABLE_STATUS);
        if uncorrectable != u32::MAX {
            advisory = uncorrectable
                & !function.read32(aer + regs::UNCORRECTABLE_MASK)
                & !function.read32(aer + regs::UNCORRECTABLE_SEVERITY);
            function.write32(aer + regs::UNCORRECTABLE_STATUS, advisory);
        }
    }
    function.write16(entry.express + express::DEVICE_STATUS, express::CORRECTABLE_DETECTED);
    counters.lock().add_correctable(bits);
    report(entry, via, Severity::Corrected, &Corrected { bits, advisory }, "");
    true
}

/// The correctable status's Advisory Non-Fatal bit.
const ADVISORY: u32 = 1 << 13;

/// Handles `entry`'s uncorrected errors, if it has any: a fatal one marks
/// it failed. Returns how bad the worst was. Also [`super::dpc`]'s, for a
/// port's own errors.
pub(super) fn uncorrected(entry: &Entry, via: &Entry) -> Option<Severity> {
    let (aer, counters) = entry.aer.as_ref()?;
    let function = &entry.function;
    let status = function.read32(aer + regs::UNCORRECTABLE_STATUS);
    let bits = status & !function.read32(aer + regs::UNCORRECTABLE_MASK);
    if status == u32::MAX || bits == 0 {
        return None;
    }
    let severity = function.read32(aer + regs::UNCORRECTABLE_SEVERITY);
    let first = regs::first_error(function.read32(aer + regs::CONTROL));
    let first_bit = 1u32.checked_shl(u32::from(first)).unwrap_or(0) & bits;
    // Read before the status is cleared, which frees the log.
    let header = (first_bit & regs::HEADER_LOGGED != 0)
        .then(|| core::array::from_fn(|word| function.read32(aer + regs::HEADER_LOG + 4 * word)));
    function.write32(aer + regs::UNCORRECTABLE_STATUS, bits);
    let device_errors =
        express::NONFATAL_DETECTED | express::FATAL_DETECTED | express::UNSUPPORTED_DETECTED;
    function.write16(entry.express + express::DEVICE_STATUS, device_errors);
    for fatal in [false, true] {
        let these = if fatal { bits & severity } else { bits & !severity };
        if these == 0 {
            continue;
        }
        counters.lock().add_uncorrectable(these, fatal);
        let mine = first_bit & these != 0;
        let what = Uncorrected {
            bits: these,
            fatal,
            first: (mine && these.count_ones() > 1).then_some(first),
            header: header.filter(|_| mine),
        };
        if fatal {
            entry.failed.store(true, Ordering::Relaxed);
            report(entry, via, Severity::Fatal, &what, "; the device is marked failed");
        } else {
            report(entry, via, Severity::Recoverable, &what, "");
        }
    }
    Some(if bits & severity == 0 { Severity::Recoverable } else { Severity::Fatal })
}

/// The part a PCIe error names in the record, as the firmware's records
/// name it ([`crate::apei`]).
struct Part(radix_hw::pci::Address);

impl fmt::Display for Part {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PCIe {}", self.0)
    }
}

/// What the record keys the function at `address` by, among PCIe functions
/// or ports.
fn number(address: radix_hw::pci::Address) -> u64 {
    u64::from(address.segment) << 16
        | u64::from(address.bus) << 8
        | u64::from(address.device & 0x1f) << 3
        | u64::from(address.function & 0x7)
}

/// Whether the log has room for a line about the port at `address` that is
/// no error's (and logs how many were left out).
pub(super) fn may_say(address: radix_hw::pci::Address) -> bool {
    let Log::Line { left_out, over } = ras::limit(ras::KEY_PORT | number(address)) else {
        return false;
    };
    if left_out > 0 {
        warn!("PCIe: {left_out} more lines about {address} in {over} were left out of the log");
    }
    true
}

/// Records an error of the function at `address` in `/kernel/ras`, and
/// says whether the log has room for its line (and logs how many the
/// last minute left out).
pub(super) fn record(
    address: radix_hw::pci::Address,
    severity: Severity,
    what: &dyn fmt::Display,
) -> bool {
    let log = ras::record(&Report {
        source: Source::Pcie,
        severity,
        kind: Kind::Pcie,
        count: 1,
        dimm: None,
        package: None,
        part: &Part(address),
        what,
        key: ras::KEY_PCIE | number(address),
    });
    let Log::Line { left_out, over } = log else { return false };
    if left_out > 0 {
        warn!("PCIe: {left_out} more errors of {address} in {over} were left out of the log");
    }
    true
}

/// Records an error of `entry`'s, reported through port `via`, and logs
/// it within the record's limit, with `tail` after the port.
fn report(entry: &Entry, via: &Entry, severity: Severity, what: &dyn fmt::Display, tail: &str) {
    let address = entry.address();
    if !record(address, severity, what) {
        return;
    }
    let (vendor, device) = entry.ids;
    let via = via.address();
    if severity.corrected() {
        warn!("PCIe: {address} ({vendor:04x}:{device:04x}) {what}; via {via}{tail}");
    } else {
        error!("PCIe: {address} ({vendor:04x}:{device:04x}) {what}; via {via}{tail}");
    }
}
