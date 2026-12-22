// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! AHCI controllers (`radix-ahci`) and the SATA disks on them, named
//! `sda`, `sdb` and on, in the order the controllers and their ports are
//! found, as Linux names them (the first `sd` letters free, which USB
//! disks share).
//!
//! [`bind`] maps a controller's registers (BAR 5), takes it over from the
//! firmware, gives it one MSI for all its ports, and finds its disks. Each
//! disk's port drives the shared queue ([`Controller`]): a command slot
//! is matched to the queue's slot in a table of the port's. The interrupt
//! handler collects the completions of each port the controller says has
//! some, then clears the controller's status for them; a port being
//! recovered is left alone, its interrupts off until it runs again. A
//! controller without MSI is polled by the threads waiting for it.
//!
//! A port with an optical drive on it (ATAPI) is the drive's, named
//! `cd0` and on ([`super::optical`]), which its thread and its disc's reads
//! share ([`super::optical_port`]): its interrupt hands a read that ended
//! back to the disc's queue, or wakes the thread, which looks at the port
//! itself.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write;

use radix_ahci::ata::{smart, trimmed};
use radix_ahci::{Absent, Hba, Port};
use radix_block::{DeviceRef, Error, Health, Info, Page, SelfTest, SelfTestState};
use radix_hal::Devices;
use radix_hw::pci::{Address, Bar, Function, Msi};
use radix_klog::{TextBuf, info, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::{Mutex, Once};

use super::optical_port::OpticalPort;
use super::queue::{self, Controller, Disk, Op, Outcome, Part, Request, Volume};
use super::{Entry, Ident, Name, Size, optical, partitions, register};
use crate::Arch;

/// The most AHCI controllers.
const MAX_HOSTS: usize = 4;
/// Ports on a controller, at most.
const PORTS: usize = 32;

/// A controller and the disks on its ports.
struct Host {
    hba: Hba,
    disks: [Once<Arc<Disk<SataPort>, Kmalloc>>; PORTS],
    /// Where it is on PCI.
    source: Address,
}

/// The controllers, for their interrupt handlers: set once each.
static HOSTS: [Once<Arc<Host, Kmalloc>>; MAX_HOSTS] = [const { Once::new() }; MAX_HOSTS];

/// The optical drives on each controller's ports, for its interrupt
/// handler: set once each. Apart from [`Host`], which is built on the
/// stack before it moves.
static DRIVES: [[Once<Arc<OpticalPort, Kmalloc>>; PORTS]; MAX_HOSTS] =
    [const { [const { Once::new() }; PORTS] }; MAX_HOSTS];

fn on_interrupt(index: usize) {
    let Some(host) = HOSTS.get(index).and_then(Once::get) else { return };
    let pending = host.hba.pending();
    if pending == 0 {
        return;
    }
    let mut left = pending;
    while left != 0 {
        let port = left.trailing_zeros() as usize;
        left &= left - 1;
        if let Some(disk) = host.disks[port].get() {
            disk.collect(0);
        } else if let Some(drive) = DRIVES[index][port].get() {
            drive.interrupt(&host.hba, port);
        } else {
            host.hba.quiet(port);
        }
    }
    host.hba.acknowledge(pending);
}

/// A disk's port as the queue drives it.
pub struct SataPort {
    port: Port,
    /// Which queue slot each command slot's request is.
    owner: [u8; PORTS],
    /// The disk's name, for the log.
    name: Name,
}

/// The port's op for `op`; `None` for a SCSI query, which a SATA port
/// does not take.
fn port_op(op: Op) -> Option<radix_ahci::Op> {
    Some(match op {
        Op::Read => radix_ahci::Op::Read,
        Op::Write => radix_ahci::Op::Write,
        Op::WriteThrough => radix_ahci::Op::WriteThrough,
        Op::Flush => radix_ahci::Op::Flush,
        Op::Discard(count) => radix_ahci::Op::Trim(count),
        Op::Smart(feature, low) => radix_ahci::Op::Smart(feature, low),
        Op::PowerMode => radix_ahci::Op::PowerMode,
        Op::Standby => radix_ahci::Op::Standby,
        Op::LinkRest(on) => radix_ahci::Op::LinkRest(on),
        Op::Query(_) => return None,
    })
}

/// `request`'s op and first sector as the disk counts them: in its own
/// logical sectors, which are a block layer's sector or eight.
fn in_disk_sectors(request: &Request<'_>) -> Option<(radix_ahci::Op, u64)> {
    let unit = request.unit;
    let op = match port_op(request.op)? {
        radix_ahci::Op::Trim(count) => radix_ahci::Op::Trim(count / unit),
        op => op,
    };
    Some((op, request.sector / unit))
}

impl Controller for SataPort {
    fn room(&self, op: Op, _segments: usize) -> bool {
        // A query has no room to wait for: it is refused when submitted.
        port_op(op).is_none_or(|op| self.port.room(op))
    }

    fn alone(&self, op: Op) -> bool {
        port_op(op).is_some_and(|op| self.port.alone(op))
    }

    fn submit(&mut self, slot: u8, request: &Request<'_>, _more: bool) -> Result<(), Error> {
        let (op, sector) = in_disk_sectors(request).ok_or(Error::Unsupported)?;
        let tag = self.port.submit(op, sector, request.data).map_err(|err| match err {
            radix_ahci::Error::BadRequest => Error::OutOfRange,
            _ => Error::Io,
        })?;
        self.owner[usize::from(tag) % PORTS] = slot;
        Ok(())
    }

    fn complete(&mut self) -> Option<(u8, Outcome)> {
        let (tag, outcome) = self.port.complete()?;
        let outcome = match outcome {
            radix_ahci::Outcome::Done => Outcome::Done,
            radix_ahci::Outcome::Failed => Outcome::Failed,
            radix_ahci::Outcome::Retry => Outcome::Retry,
        };
        Some((self.owner[usize::from(tag) % PORTS], outcome))
    }

    fn stopped(&self) -> bool {
        self.port.stopped()
    }

    fn recover(lanes: &mut [Part<SataPort>]) {
        for lane in lanes {
            lane.recover_port();
        }
    }

    fn reset(lanes: &mut [Part<SataPort>]) -> bool {
        for lane in lanes {
            lane.reset_link();
        }
        true
    }

    fn health(disk: &Disk<SataPort>, _target: u32, page: &mut Page) -> Result<Health, Error> {
        let on = disk.controller(|lane| lane.port.identity().and_then(|id| id.smart));
        match on.ok_or(Error::Io)? {
            None => return Err(Error::Unsupported),
            Some(false) => return Ok(Health::AtaOff),
            Some(true) => {}
        }
        // Whether it sleeps, asked by a command no disk spins up for: a
        // SMART read would wake it, and a disk that does not say is left
        // alone too.
        let asked = Request { op: Op::PowerMode, target: 0, sector: 0, data: &[], unit: 1 };
        let count = match disk.request(&asked) {
            Ok(()) => disk.controller(|lane| lane.port.power_mode_count()).flatten(),
            Err(_) => None,
        };
        if radix_ahci::ata::asleep(count) {
            return Ok(Health::Asleep);
        }
        // The data, then the thresholds, each 512 bytes, alone.
        for (feature, at) in [(smart::READ_DATA, 0), (smart::READ_THRESHOLDS, 512)] {
            let data = [(page.phys() + at, 512)];
            let op = Op::Smart(feature, 0);
            disk.request(&Request { op, target: 0, sector: 0, data: &data, unit: 1 })?;
        }
        radix_hw::device_wrote(&mut page.bytes_mut()[..1024]);
        Ok(Health::Ata)
    }

    fn self_test(
        disk: &Disk<SataPort>,
        _target: u32,
        test: SelfTest,
        page: &mut Page,
    ) -> Result<SelfTestState, Error> {
        let said = disk.controller(|lane| lane.port.identity().map(|id| (id.smart, id.self_test)));
        // A disk whose SMART is off runs no self-test until it is on.
        let Some((Some(true), identify_says)) = said.ok_or(Error::Io)? else {
            return Err(Error::Unsupported);
        };
        let routine = match test {
            SelfTest::Status => None,
            SelfTest::Short => Some(smart::SHORT_SELF_TEST),
            SelfTest::Extended => Some(smart::EXTENDED_SELF_TEST),
            SelfTest::Abort => Some(smart::ABORT_SELF_TEST),
        };
        let command = |feature: u8, low: u8, data: &[(u64, u32)]| {
            let op = Op::Smart(feature, low);
            disk.request(&Request { op, target: 0, sector: 0, data, unit: 1 })
        };
        // The SMART data in the page's second 512 bytes: whether the disk
        // runs self-tests, which IDENTIFY's word 84 says of some disks
        // and not of others, QEMU's among them, and after a routine
        // starts, how it goes (bytes 363 to 376).
        let data = |page: &mut Page| -> Result<(), Error> {
            command(smart::READ_DATA, 0, &[(page.phys() + 512, 512)])?;
            radix_hw::device_wrote(&mut page.bytes_mut()[512..1024]);
            Ok(())
        };
        data(page)?;
        let can = smart::CAN_EXECUTE_OFFLINE | smart::CAN_SELF_TEST;
        if !identify_says && page.bytes()[512 + smart::OFFLINE_CAPABILITY] & can != can {
            return Err(Error::Unsupported);
        }
        if let Some(routine) = routine {
            command(smart::EXECUTE_OFFLINE, routine, &[])?;
            data(page)?;
        }
        // The log in the first 512 bytes.
        command(smart::READ_LOG, smart::LOG_SELF_TEST, &[(page.phys(), 512)])?;
        radix_hw::device_wrote(&mut page.bytes_mut()[..512]);
        let data = &page.bytes()[512..1024];
        // The high nibble 0xF while one runs, with tenths left below it.
        let status = data[363];
        let running = status >> 4 == 0xf;
        let extended = match data[373] {
            0xff => u16::from_le_bytes([data[375], data[376]]),
            minutes => u16::from(minutes),
        };
        Ok(SelfTestState {
            kind: Health::Ata,
            running,
            percent_left: if running { (status & 0xf).min(10) * 10 } else { 0 },
            minutes: (u16::from(data[372]), extended),
        })
    }
}

impl SataPort {
    /// Restarts the port after an error stopped it.
    fn recover_port(&mut self) {
        if !self.port.stopped() {
            return;
        }
        let status = self.port.stop_status().unwrap_or(0);
        self.port.recover(&mut queue::delay);
        let errors = self.port.errors().0;
        if self.port.dead() {
            warn!(
                "Disk: {}: an error stopped its port (status {status:#x}), which did not \
                 restart: the disk is gone, and its requests fail",
                self.name
            );
        } else {
            warn!(
                "Disk: {}: an error stopped its port (status {status:#x}); it runs again \
                 ({errors} {} since boot)",
                self.name,
                if errors == 1 { "error" } else { "errors" }
            );
        }
    }

    /// Resets the port's link after a request went unanswered too long.
    fn reset_link(&mut self) {
        self.port.reset(&mut queue::delay);
        if self.port.dead() {
            warn!(
                "Disk: {}: a request went unanswered for 30 s, and after a link reset the \
                 disk is gone, or another one is there: its requests fail",
                self.name
            );
        } else {
            warn!(
                "Disk: {}: a request went unanswered for 30 s; the link was reset, and \
                 what was in flight goes again",
                self.name
            );
        }
    }
}

/// Whether the SATA disks' links rest while they carry nothing (ADR 1184),
/// which the kernel setting `sata.link_power` says. Held while it changes.
static LINKS_REST: Mutex<bool> = Mutex::new(false);

/// How long a link has to wake before a change of its PhyRdy signal is an
/// error again, in microseconds: the most that it takes to leave Slumber
/// (Serial ATA 3.5, 8.1).
const LINK_WAKES_US: u32 = 10_000;

/// Whether the SATA disks' links rest while they carry nothing.
pub fn links_rest() -> bool {
    *LINKS_REST.lock()
}

/// Lets the SATA disks' links rest while they carry nothing, or keeps them
/// awake. An optical drive's stays awake, as some do not come back from
/// their rest. From a thread that may sleep.
pub fn set_links_rest(rest: bool) {
    let mut now = LINKS_REST.lock();
    if *now == rest {
        return;
    }
    let (mut resting, mut links) = (0, 0);
    let hosts = HOSTS.iter().filter_map(Once::get);
    for disk in hosts.flat_map(|host| host.disks.iter().filter_map(Once::get)) {
        links += 1;
        resting += usize::from(set_link_rests(disk, rest));
    }
    *now = rest;
    if links > 0 {
        info!("Disk: {resting} of {links} SATA links rest while they carry nothing");
    }
}

/// Lets `disk`'s link rest, or keeps it awake; returns whether it rests. A
/// port that is being recovered is left as it is.
fn set_link_rests(disk: &Disk<SataPort>, rest: bool) -> bool {
    let ask_disk = |on: bool| {
        if disk.controller(|lane| lane.port.disk_rests_link()) == Some(true) {
            let op = Op::LinkRest(on);
            // A disk that refuses is in the log, and its link still rests
            // when the controller says so.
            let _ = disk.request(&Request { op, target: 0, sector: 0, data: &[], unit: 1 });
        }
    };
    // The disk asks for its link's rest only while the controller agrees.
    if rest {
        let rests = disk.controller_mut(|lane| lane.port.let_link_rest()) == Some(true);
        if rests {
            ask_disk(true);
        }
        return rests;
    }
    if disk.controller(|lane| lane.port.link_rests()) == Some(true) {
        ask_disk(false);
        disk.controller_mut(|lane| lane.port.wake_link());
        queue::delay(LINK_WAKES_US);
        disk.controller_mut(|lane| lane.port.watch_link());
    }
    false
}

/// Sets up the AHCI controller `function` and the disks and optical
/// drives on it, counting them in `next` and `drives`. Kept out of the
/// frame of `init`'s scan.
#[inline(never)]
pub fn bind(
    function: &Function,
    (next, drives): (&mut usize, &mut usize),
) -> Result<(), &'static str> {
    let index = HOSTS.iter().position(|host| host.get().is_none()).ok_or("too many controllers")?;
    function.enable_memory_and_dma();
    let Some(Bar::Memory { address, size, .. }) = function.bar(radix_ahci::BAR) else {
        return Err("its registers (BAR 5) are not in memory");
    };
    let regs = usize::try_from(size)
        .ok()
        .and_then(|size| <Arch as Devices>::map_device(address, size))
        .ok_or("its registers could not be mapped")?;
    let hba = Hba::new(regs, &mut queue::delay).map_err(|err| err.as_str())?;
    if !hba.wide() {
        // Its buffers would need to be in the first 4 GiB, which page
        // caches are not kept to.
        return Err("it reaches only the first 4 GiB of memory, which is not supported");
    }
    let (major, minor) = hba.version();
    let (ports, slots, ncq) = (hba.implemented().count_ones(), hba.slots(), hba.ncq());
    let source = function.address();
    let host = Host { hba, disks: [const { Once::new() }; PORTS], source };
    let host = Arc::try_new_in(host, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| "out of memory")?;
    let _ = HOSTS[index].set(host.clone());
    // One MSI for every port, if the controller and the kernel have one;
    // otherwise its disks are polled.
    let interrupt = Msi::find(function).and_then(|msi| {
        let (vector, message) = <Arch as Devices>::allocate_interrupt(source, on_interrupt, index)?;
        msi.enable(function, message);
        Some(vector)
    });
    if interrupt.is_some() {
        host.hba.enable_interrupts();
    }
    let mut how = TextBuf::<24>::new();
    let _ = match interrupt {
        Some(vector) => write!(how, "MSI vector {vector:#x}"),
        None => how.write_str("polled"),
    };
    info!(
        "Disk: AHCI {major}.{minor} controller at {}: {ports} {}, {slots} command slots{}, {how}",
        function.address(),
        if ports == 1 { "port" } else { "ports" },
        if ncq { ", NCQ" } else { "" },
    );
    // Room for the ports while their links come up, a few kilobytes: on
    // the heap, built a port at a time.
    let mut ports = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    ports.try_reserve_exact(PORTS).map_err(|_| "out of memory")?;
    while ports.len() < PORTS {
        let _ = ports.push_within_capacity(None);
    }
    let mut alloc = |pages: usize| <Arch as Devices>::alloc_dma(source, pages, false);
    host.hba.probe(&mut ports, &mut alloc, &mut queue::delay, &mut |number, found| match found {
        Ok(port) if port.packet_identity().is_some() => {
            if add_drive(&host, index, number, port, interrupt.is_some()) {
                *drives += 1;
            }
        }
        Ok(port) => {
            if let Err(why) = add(&host, number, port, next, interrupt.is_some()) {
                warn!("Disk: AHCI port {number} at {}: {why}", function.address());
            }
        }
        Err(Absent::NoLink) => {
            info!(
                "Disk: AHCI port {number} at {}: a device whose link did not come up",
                function.address()
            );
        }
        Err(why) => info!("Disk: AHCI port {number} at {}: {why}; not used", function.address()),
    });
    Ok(())
}

/// Sets up the optical drive on port `number` of `host`, the controller
/// at `index`, which raises interrupts if `interrupt`. Kept out of the
/// frame of [`bind`]'s scan.
#[inline(never)]
fn add_drive(host: &Host, index: usize, number: usize, port: Port, interrupt: bool) -> bool {
    match optical::add_ahci(port, number, host.source, interrupt) {
        Ok((thread, drive)) => {
            let _ = DRIVES[index][number].set(drive);
            optical::release(&thread);
            true
        }
        Err(why) => {
            warn!("Disk: AHCI port {number} at {}: {why}", host.source);
            false
        }
    }
}

/// Sets up the disk on port `number` of `host`, counted in `next`.
fn add(
    host: &Host,
    number: usize,
    port: Port,
    next: &mut usize,
    interrupt: bool,
) -> Result<(), &'static str> {
    let (letter, name) = super::take_sd_name().ok_or("too many SATA and USB disks")?;
    add_named(host, number, port, interrupt, &name)
        .inspect_err(|_| super::give_back_sd_letter(letter))?;
    *next += 1;
    Ok(())
}

/// The disk of `controller`, on the heap. Kept out of the frame of
/// [`add_named`], which the scan's runs in: the disk is built on the
/// stack before it moves.
#[inline(never)]
fn new_disk(
    controller: SataPort,
    info: Info,
    (write_cache, fua): (bool, bool),
    interrupt: bool,
    source: Address,
) -> Result<Arc<Disk<SataPort>, Kmalloc>, &'static str> {
    let name = controller.name.clone();
    let controller = queue::part(controller).ok_or("out of memory")?;
    let once = core::iter::once(controller);
    let disk =
        Disk::new(once, info, write_cache, fua, interrupt, name, source).ok_or("out of memory")?;
    Arc::try_new_in(disk, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| "out of memory")
}

/// Sets up the disk on port `number` of `host`, named `name`.
fn add_named(
    host: &Host,
    number: usize,
    port: Port,
    interrupt: bool,
    name: &Name,
) -> Result<(), &'static str> {
    let found = port.info();
    let identity = port.identity().copied();
    // The disk counts in its own sectors, the block layer in 512 bytes.
    let unit = u64::from(found.sector_size) / radix_block::SECTOR;
    let info = Info {
        sectors: found.sectors.saturating_mul(unit),
        logical_block: found.sector_size,
        block_size: found.block_size,
        read_only: false,
        max_segments: radix_ahci::MAX_SEGMENTS,
        discard_sectors: found.trim_sectors.saturating_mul(unit),
        // A disk that does not say spins, as Linux takes it.
        rotational: found.rotational.unwrap_or(true),
    };
    let controller = SataPort { port, owner: [0; PORTS], name: name.clone() };
    let caching = (found.write_cache, found.fua);
    let disk = new_disk(controller, info, caching, interrupt, host.source)?;
    let _ = host.disks[number].set(disk.clone());
    let model = identity.as_ref().map_or("", |id| trimmed(&id.model));
    let mut queued = TextBuf::<24>::new();
    if found.queued {
        let _ = write!(queued, ", NCQ depth {}", found.depth);
    }
    info!(
        "Disk: {name} is a SATA disk of {} on AHCI port {number}: {model}, {} bytes a \
         block{}{queued}{}{}{}{}",
        Size(info.sectors * radix_block::SECTOR),
        info.block_size,
        super::sector_note(&info),
        if found.write_cache { ", write cache" } else { "" },
        if found.fua { ", FUA" } else { "" },
        if info.discard_sectors > 0 { ", TRIM" } else { "" },
        if info.rotational { "" } else { ", solid state" },
    );
    let volume = Volume::new(disk, 0, info).ok_or("out of memory")?;
    let device: DeviceRef =
        Arc::try_new_in(volume, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| "out of memory")?;
    let ident = identity.map(|id| Ident {
        model: id.model,
        serial: super::padded(&id.serial),
        firmware: id.firmware,
    });
    register(Entry { name: name.clone(), device: device.clone(), place: None, ident });
    partitions(name, &device);
    Ok(())
}
