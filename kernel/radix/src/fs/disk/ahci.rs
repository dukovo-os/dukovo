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
//! A disk may come or go while the machine runs (ADR 0673). A port with
//! nothing on it tells when that changes, and one whose link went down
//! stops, as after any error; either wakes the `ahci-ports` thread, which
//! sees to the ports one at a time: it gives up on a disk that is gone, as
//! on a USB disk that was unplugged, and sets up one that is there. A disk
//! that comes back within the second a link is given to come up again goes
//! on, if it is the same one. [`let_go`] ends a disk's use so that it can
//! be pulled out, and [`rescan`] sets those up again that were not. An
//! optical drive that is pulled out stays, not working, until the machine
//! restarts.
//!
//! A port with an optical drive on it (ATAPI) is the drive's, named
//! `cd0` and on ([`super::optical`]), which its thread and its disc's reads
//! share ([`super::optical_port`]): its interrupt hands a read that ended
//! back to the disc's queue, or wakes the thread, which looks at the port
//! itself.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicU32, Ordering};

use radix_ahci::ata::{smart, trimmed};
use radix_ahci::{Absent, Hba, Port};
use radix_block::{DeviceRef, Error, Health, Info, Page, SelfTest, SelfTestState};
use radix_hal::Devices;
use radix_hw::pci::{Address, Bar, Function, Msi};
use radix_klog::{TextBuf, error, info, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::rcu::RcuCell;
use radix_sync::{Mutex, Once};

use super::optical_port::OpticalPort;
use super::queue::{self, Controller, Disk, Op, Outcome, Part, Request, Submitted, Volume};
use super::{Entry, Ident, Kept, Name, Size, optical, partitions, register, selftest};
use crate::Arch;
use crate::sched::{self, Options, ThreadRef};

/// The most AHCI controllers.
const MAX_HOSTS: usize = 4;
/// Ports on a controller, at most.
const PORTS: usize = 32;

/// How often the ports of a controller without an interrupt are looked at,
/// in nanoseconds.
const POLL_NS: u64 = 1_000_000_000;

/// A controller.
struct Host {
    hba: Hba,
    /// Its number, in [`HOSTS`].
    index: usize,
    /// Where it is on PCI.
    source: Address,
    /// Whether it raises interrupts.
    interrupt: bool,
    /// The ports the `ahci-ports` thread is to look at, a bit each.
    news: AtomicU32,
    /// The ports whose bay's light is on, a bit each. Held while the
    /// controller is told.
    lit: Mutex<u32>,
}

/// The controllers, for their interrupt handlers: set once each.
static HOSTS: [Once<Arc<Host, Kmalloc>>; MAX_HOSTS] = [const { Once::new() }; MAX_HOSTS];

/// The disks on each controller's ports, for its interrupt handler, which
/// reads them without a lock: one may leave at any time.
type Slot = RcuCell<Option<DiskRef>, Kmalloc>;
type DiskRef = Arc<Disk<SataPort>, Kmalloc>;
static DISKS: [[Once<Slot>; PORTS]; MAX_HOSTS] =
    [const { [const { Once::new() }; PORTS] }; MAX_HOSTS];

/// The optical drives on each controller's ports, for its interrupt
/// handler: set once each.
static DRIVES: [[Once<Arc<OpticalPort, Kmalloc>>; PORTS]; MAX_HOSTS] =
    [const { [const { Once::new() }; PORTS] }; MAX_HOSTS];

/// Held while a port's disk comes or goes.
static PLUG: Mutex<()> = Mutex::new(());
/// The `ahci-ports` thread.
static THREAD: Once<ThreadRef> = Once::new();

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
        if let Some(drive) = DRIVES[index][port].get() {
            drive.interrupt(&host.hba, port);
        } else if !host.collect(port) {
            host.hba.quiet(port);
            host.tell(port);
        }
    }
    host.hba.acknowledge(pending);
}

impl Host {
    /// The disk on port `number`, if there is one.
    fn disk(&self, number: usize) -> Option<DiskRef> {
        DISKS[self.index][number].get()?.read(Clone::clone)
    }

    /// Makes `now` the disk on port `number`, or none.
    fn set_disk(&self, number: usize, now: Option<DiskRef>) -> Result<(), &'static str> {
        const NO_MEMORY: &str = "out of memory";
        let place = &DISKS[self.index][number];
        match place.get() {
            Some(slot) => slot.replace(now).map(drop).map_err(|_| NO_MEMORY),
            None => {
                let slot =
                    RcuCell::new_in(now, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| NO_MEMORY)?;
                place.set(slot).map(drop).map_err(|_| "its port was taken")
            }
        }
    }

    /// Takes in what the disk on port `number` finished, and has the thread
    /// see to one that stopped; false when none is there.
    fn collect(&self, number: usize) -> bool {
        let Some(slot) = DISKS[self.index][number].get() else { return false };
        slot.read(|disk| {
            let Some(disk) = disk else { return false };
            disk.collect(0);
            if disk.needs_attention() {
                self.tell(number);
            }
            true
        })
    }

    /// Has the `ahci-ports` thread look at port `number`.
    fn tell(&self, number: usize) {
        self.news.fetch_or(1 << number, Ordering::AcqRel);
        if let Some(thread) = THREAD.get() {
            sched::wake(thread);
        }
    }

    /// Whether port `number` is wired and has no optical drive.
    fn is_for_disks(&self, number: usize) -> bool {
        self.hba.implemented() & (1 << number) != 0 && DRIVES[self.index][number].get().is_none()
    }

    /// Sees to port `number`: gives up on a disk that is gone, and sets up
    /// one that came. From the thread.
    fn look(&self, number: usize) {
        let _plug = PLUG.lock();
        if !self.is_for_disks(number) {
            return;
        }
        if let Some(disk) = self.disk(number) {
            // A thread that waits for the disk may be at it already, and
            // tells if the disk is gone.
            disk.attend_if_stopped();
            if disk.controller(|lane| lane.port.dead()) != Some(true) {
                return;
            }
            self.leave(number, &disk);
            warn!("Disk: {}: gone from AHCI port {number} at {}", disk.name(), self.source);
        }
        self.bring_up(number);
    }

    /// Ends the use of `disk`, on port `number`. [`PLUG`] is held.
    fn leave(&self, number: usize, disk: &Disk<SataPort>) {
        let letter = disk.controller(|lane| lane.letter);
        super::unregister(disk.name().as_str());
        disk.with_lanes(|lanes| {
            for lane in lanes {
                lane.port.let_go(&mut queue::delay);
            }
        });
        // Without memory for the empty place the disk stays in it, dead,
        // until the next one comes.
        let _ = self.set_disk(number, None);
        if let Some(letter) = letter {
            super::give_back_sd_letter(letter);
        }
    }

    /// Sets up what is on port `number`, which has nothing that uses it,
    /// and has the port tell when that changes. [`PLUG`] is held.
    fn bring_up(&self, number: usize) {
        let mut alloc = |pages: usize| <Arch as Devices>::alloc_dma(self.source, pages, false);
        let found = self.hba.bring_up(number, &mut alloc, &mut queue::delay);
        let nothing = matches!(found, Ok(None));
        let runs = match found {
            Ok(None) => false,
            Ok(Some(port)) => self.found(number, Ok(port)),
            Err(why) => self.found(number, Err(why)),
        };
        if runs {
            return;
        }
        self.hba.watch(number);
        if nothing {
            // One that came since the port was last looked at.
            if self.hba.is_present(number) {
                self.tell(number);
            }
            // The bay is empty: its light has shown where it is.
            self.locate(number, false);
        }
    }

    /// Takes in what was found on port `number`: a disk, an optical drive,
    /// or a device that is not used, for which the log says why. Returns
    /// whether the port is in use.
    fn found(&self, number: usize, found: Result<Port, Absent>) -> bool {
        let source = self.source;
        match found {
            Ok(port) if port.packet_identity().is_some() => add_drive(self, number, port),
            Ok(port) => add(self, number, port)
                .inspect_err(|why| warn!("Disk: AHCI port {number} at {source}: {why}"))
                .is_ok(),
            Err(Absent::NoLink) => {
                info!("Disk: AHCI port {number} at {source}: a device whose link did not come up");
                false
            }
            Err(why) => {
                info!("Disk: AHCI port {number} at {source}: {why}; not used");
                false
            }
        }
    }

    /// Has the light at the bay of port `number` show where it is, or no
    /// longer; false when the controller does not.
    fn locate(&self, number: usize, on: bool) -> bool {
        let bit = 1 << number;
        let mut lit = self.lit.lock();
        if (*lit & bit != 0) == on {
            return true;
        }
        let sent = self.hba.locate(number, on, &mut queue::delay);
        if sent {
            *lit = if on { *lit | bit } else { *lit & !bit };
        }
        sent
    }
}

/// The `ahci-ports` thread: looks at each port that has news.
fn run(_: usize) {
    if let Some(me) = sched::current() {
        let _ = THREAD.set(me);
    }
    let hosts = || HOSTS.iter().map_while(Once::get);
    loop {
        let mut polled = false;
        for host in hosts() {
            if !host.interrupt {
                polled = true;
                for number in (0..PORTS).filter(|&number| host.is_for_disks(number)) {
                    if !host.collect(number) && host.hba.has_changed(number) {
                        host.tell(number);
                    }
                }
            }
            let mut news = host.news.swap(0, Ordering::AcqRel);
            while news != 0 {
                let number = news.trailing_zeros() as usize;
                news &= news - 1;
                host.look(number);
            }
        }
        if hosts().all(|host| host.news.load(Ordering::Acquire) == 0) {
            if polled {
                sched::block_until(sched::now_ns().saturating_add(POLL_NS), "ahci-ports");
            } else {
                sched::block("ahci-ports");
            }
        }
    }
}

/// Starts the thread, once the disks are found, if there is a controller.
pub fn start() {
    if HOSTS[0].get().is_none() {
        return;
    }
    if let Err(err) = sched::spawn("ahci-ports", run, 0, Options::new()) {
        error!("Disk: could not start the thread `ahci-ports`: {err}; SATA disks stay as they are");
    }
}

/// The controller and port of the SATA disk `name`.
fn port_of(name: &str) -> Option<(&'static Host, usize, DiskRef)> {
    HOSTS.iter().map_while(Once::get).find_map(|host| {
        (0..PORTS).find_map(|number| {
            let disk = host.disk(number).filter(|disk| disk.name().as_str() == name)?;
            Some((&**host, number, disk))
        })
    })
}

/// Has the SATA disk `name` let go of, so that it can be pulled out: its
/// write cache is emptied, and it stops spinning.
///
/// # Errors
///
/// Why it is kept; nothing has changed then.
pub fn let_go(name: &str) -> Result<(), Kept> {
    let _plug = PLUG.lock();
    let Some((host, number, disk)) = port_of(name) else { return Ok(()) };
    super::withdraw(|| core::iter::once(disk.name().clone()))?;
    host.leave(number, &disk);
    host.hba.watch(number);
    if !host.hba.is_present(number) {
        // Pulled out before the port was watched.
        host.tell(number);
    }
    info!("Disk: {name}: let go; it can be taken out");
    Ok(())
}

/// Sets up every disk that is on a port and not in use: one that was let
/// go of, or that did not start.
pub fn rescan() {
    for host in HOSTS.iter().map_while(Once::get) {
        for number in (0..PORTS).filter(|&number| host.is_for_disks(number)) {
            let _plug = PLUG.lock();
            if host.disk(number).is_none() && host.hba.is_present(number) {
                host.bring_up(number);
            }
        }
    }
}

/// Whether the light at the bay of the SATA disk `name` is on; `None` when
/// its controller has no such lights.
pub fn is_lit(name: &str) -> Option<bool> {
    let (host, number, _) = port_of(name)?;
    host.hba.has_lights().then(|| *host.lit.lock() & (1 << number) != 0)
}

/// Turns that light on or off; false when the controller does not.
pub fn light(name: &str, on: bool) -> bool {
    port_of(name).is_some_and(|(host, number, _)| host.hba.has_lights() && host.locate(number, on))
}

/// Where the SATA disk `name` is: the controller and its port.
pub fn place(name: &str) -> Option<(Address, usize)> {
    port_of(name).map(|(host, number, _)| (host.source, number))
}

/// A disk's port as the queue drives it.
pub struct SataPort {
    port: Port,
    /// Which queue slot each command slot's request is.
    owner: [u8; PORTS],
    /// The disk's name, for the log.
    name: Name,
    /// The number of its letter, to give back when it leaves.
    letter: u32,
    /// The controller, and the port's number there: for the thread, which
    /// is told when the disk is gone.
    host: &'static Host,
    number: usize,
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

    fn submit(&mut self, slot: u8, request: &Request<'_>, _more: bool) -> Result<Submitted, Error> {
        let (op, sector) = in_disk_sectors(request).ok_or(Error::Unsupported)?;
        let tag = self.port.submit(op, sector, request.data).map_err(|err| match err {
            radix_ahci::Error::BadRequest => Error::OutOfRange,
            _ => Error::Io,
        })?;
        self.owner[usize::from(tag) % PORTS] = slot;
        Ok(Submitted::Started)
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
        selftest::sata(disk, identify_says, test, page)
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
            self.host.tell(self.number);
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
            self.host.tell(self.number);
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
    for host in HOSTS.iter().map_while(Once::get) {
        for disk in (0..PORTS).filter_map(|number| host.disk(number)) {
            links += 1;
            resting += usize::from(set_link_rests(&disk, rest));
        }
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
    // One MSI for every port, if the controller and the kernel have one;
    // otherwise its disks are polled.
    let interrupt = Msi::find(function).and_then(|msi| {
        let (vector, message) = <Arch as Devices>::allocate_interrupt(source, on_interrupt, index)?;
        msi.enable(function, message);
        Some(vector)
    });
    let host = Host {
        hba,
        index,
        source,
        interrupt: interrupt.is_some(),
        news: AtomicU32::new(0),
        lit: Mutex::new(0),
    };
    let host = Arc::try_new_in(host, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| "out of memory")?;
    let host = HOSTS[index].set(host).map_err(|_| "its number was taken")?;
    if host.interrupt {
        host.hba.enable_interrupts();
    }
    let mut how = TextBuf::<24>::new();
    let _ = match interrupt {
        Some(vector) => write!(how, "MSI vector {vector:#x}"),
        None => how.write_str("polled"),
    };
    info!(
        "Disk: AHCI {major}.{minor} controller at {source}: {ports} {}, {slots} command slots{}, \
         {how}",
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
    let mut used = 0u32;
    host.hba.probe(&mut ports, &mut alloc, &mut queue::delay, &mut |number, found| {
        if host.found(number, found) {
            used |= 1 << number;
            let is_disk = DRIVES[index][number].get().is_none();
            *(if is_disk { &mut *next } else { &mut *drives }) += 1;
        }
    });
    for number in (0..PORTS).filter(|number| used & (1 << number) == 0) {
        host.hba.watch(number);
    }
    Ok(())
}

/// Sets up the optical drive on port `number` of `host`. Kept out of the
/// frame of [`bind`]'s scan.
#[inline(never)]
fn add_drive(host: &Host, number: usize, port: Port) -> bool {
    match optical::add_ahci(port, number, host.source, host.interrupt) {
        Ok((thread, drive)) => {
            let _ = DRIVES[host.index][number].set(drive);
            optical::release(&thread);
            true
        }
        Err(why) => {
            warn!("Disk: AHCI port {number} at {}: {why}", host.source);
            false
        }
    }
}

/// Sets up the disk on port `number` of `host`.
fn add(host: &Host, number: usize, port: Port) -> Result<(), &'static str> {
    let (letter, name) = super::take_sd_name().ok_or("too many SATA and USB disks")?;
    add_named(host, number, port, (letter, &name))
        .inspect_err(|_| super::give_back_sd_letter(letter))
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
) -> Result<DiskRef, &'static str> {
    let name = controller.name.clone();
    let controller = queue::part(controller).ok_or("out of memory")?;
    let once = core::iter::once(controller);
    let disk =
        Disk::new(once, info, write_cache, fua, interrupt, name, source).ok_or("out of memory")?;
    Arc::try_new_in(disk, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| "out of memory")
}

/// Sets up the disk on port `number` of `host`, named `name` after
/// `letter`. Kept out of the frame of [`Host::found`].
#[inline(never)]
fn add_named(
    host: &Host,
    number: usize,
    port: Port,
    (letter, name): (u32, &Name),
) -> Result<(), &'static str> {
    let host = HOSTS[host.index].get().ok_or("its controller is not set up")?;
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
    let controller = SataPort { port, owner: [0; PORTS], name: name.clone(), letter, host, number };
    let caching = (found.write_cache, found.fua);
    let interrupt = host.interrupt;
    let disk = new_disk(controller, info, caching, interrupt, host.source)?;
    let volume = Volume::new(disk.clone(), 0, info).ok_or("out of memory")?;
    let device: DeviceRef =
        Arc::try_new_in(volume, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| "out of memory")?;
    // Last of what can fail: a disk in its port gives its letter back as it
    // leaves, and [`add`] gives it back for one that did not come.
    host.set_disk(number, Some(disk.clone()))?;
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
    {
        // One that came while the machine runs rests as the others do. A
        // change of the setting that did not see it ends first.
        let rest = LINKS_REST.lock();
        if *rest {
            set_link_rests(&disk, true);
        }
    }
    let ident = identity.map(|id| Ident {
        model: id.model,
        serial: super::padded(&id.serial),
        firmware: id.firmware,
    });
    register(Entry {
        name: name.clone(),
        device: device.clone(),
        place: None,
        transport: Some("sata"),
        ident,
    });
    partitions(name, &device);
    Ok(())
}
