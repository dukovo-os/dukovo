// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! NVMe controllers (`radix-nvme`) and their namespaces, named `nvme0n1`,
//! `nvme0n2` and on after the controller's number and the namespace's ID,
//! as Linux names them.
//!
//! [`bind`] maps a controller's registers (BAR 0), takes it over, and
//! makes an I/O queue pair for each CPU, up to [`MAX_LANES`] and what the
//! controller grants: the lanes of one disk ([`Disk`]), which its
//! namespaces share, each a volume of it. Lane *k*'s completions raise an
//! MSI-X interrupt aimed at CPU *k*, whose handler collects that lane; a
//! controller without MSI-X vectors to spare is polled by the threads
//! waiting for it. A controller that takes shadow doorbells, as ones that
//! hypervisors emulate may, is given them: its lanes write a doorbell
//! register, an exit from the virtual machine, only when it asks. A
//! request that goes unanswered has the controller reset and its queues
//! made again ([`Controller::reset`]), and before the machine is powered
//! off each controller is told to shut down ([`shutdown`]).
//!
//! A controller in a hot-plug slot ([`crate::pcie`], ADR 0672) comes and
//! goes while the machine runs: [`let_go`] ends its use so that it can be
//! taken out, [`give_up`] is for one that is gone, and [`revive`] sets one
//! up again whose link was reset, with the requests that were in flight.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicBool, Ordering};

use radix_block::{DeviceRef, Error, Health, Info, Page, SelfTest, SelfTestState};
use radix_hal::{Devices, Smp};
use radix_hw::pci::{Address, Bar, Function, MsiX};
use radix_hw::{Mmio, MsiMessage};
use radix_klog::{TextBuf, info, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_nvme::identify::{self, Unusable};
use radix_nvme::{Lane, Nvme, Shadow, command};
use radix_sync::rcu::RcuCell;
use radix_sync::{Mutex, Once, SpinLock};

use super::queue::{self, Controller, Disk, Op, Outcome, Part, Request, Volume};
use super::{Entry, Ident, Kept, Name, Size, partitions, register};
use crate::Arch;

/// The driver's name, its crate's.
pub const DRIVER: &str = "radix-nvme";
/// The most NVMe controllers.
const MAX_HOSTS: usize = 8;
/// The most lanes, I/O queue pairs, of a controller: CPUs past it share
/// them. Device vectors are numbered for the whole machine, and 160 must
/// do for every controller.
pub const MAX_LANES: usize = 16;

const _: () = assert!(radix_nvme::SLOTS == queue::SLOTS);

/// The most places on PCI whose shadow doorbells are kept.
const MAX_SHADOWS: usize = 32;
/// The most windows of registers kept: a controller's own, and those of
/// its MSI-X table.
const MAX_WINDOWS: usize = 64;

/// A controller, for its admin commands.
struct Host {
    nvme: Mutex<Nvme>,
    /// Its lanes' interrupts; `None` once it is let go or gone.
    vectors: Mutex<Option<Vectors>>,
    /// `nvme0`, for the log.
    name: Name,
    /// Where it is on PCI.
    address: Address,
    /// It was let go, or is gone: its number is free.
    left: AtomicBool,
}

/// A controller that is set up: itself, and its lanes as one disk.
#[derive(Clone)]
struct Bound {
    host: Arc<Host, Kmalloc>,
    disk: Arc<Disk<NvmeLane>, Kmalloc>,
}

/// The controllers by number, for their interrupt handlers, which read
/// them without a lock: one may leave at any time.
type Slot = RcuCell<Option<Bound>, Kmalloc>;
static HOSTS: [Once<Slot>; MAX_HOSTS] = [const { Once::new() }; MAX_HOSTS];

/// The shadow doorbells of the controllers that take them, by the place
/// on PCI whose controller uses them: kept for the next one there.
static SHADOWS: [Once<(Address, Shadow)>; MAX_SHADOWS] = [const { Once::new() }; MAX_SHADOWS];

/// The windows of registers mapped, by physical address. A mapping is for
/// good, and a controller put into a slot has the addresses of the one
/// before it.
static WINDOWS: SpinLock<[Option<(u64, Mmio)>; MAX_WINDOWS]> =
    SpinLock::new([const { None }; MAX_WINDOWS]);

/// The `len` bytes of registers at `phys`, mapped once for good.
fn registers(phys: u64, len: usize) -> Option<Mmio> {
    let find = |windows: &[Option<(u64, Mmio)>; MAX_WINDOWS]| {
        let mut kept = windows.iter().flatten().filter(|(at, _)| *at == phys);
        kept.find_map(|(_, window)| window.window(0, len))
    };
    if let Some(window) = find(&WINDOWS.lock()) {
        return Some(window);
    }
    let window = <Arch as Devices>::map_device(phys, len)?;
    if let Some(free) = WINDOWS.lock().iter_mut().find(|kept| kept.is_none()) {
        *free = Some((phys, window.clone()));
    }
    Some(window)
}

/// The shadow doorbells of the controller at `source`, made with `alloc`
/// if none there had any; `None` when there is no memory or no room.
fn shadow_of(
    source: Address,
    alloc: &mut dyn FnMut(usize) -> Option<radix_hal::Dma>,
) -> Option<&'static Shadow> {
    let kept = SHADOWS.iter().map_while(Once::get).find(|(at, _)| *at == source);
    if let Some((_, shadow)) = kept {
        return Some(shadow);
    }
    let free = SHADOWS.iter().find(|kept| kept.get().is_none())?;
    let shadow = alloc(Shadow::PAGES).and_then(Shadow::new)?;
    free.set((source, shadow)).ok().map(|(_, shadow)| shadow)
}

/// Controller `index`, if there is one.
fn bound(index: usize) -> Option<Bound> {
    let bound = HOSTS.get(index)?.get()?.read(Clone::clone)?;
    (!bound.host.left.load(Ordering::Acquire)).then_some(bound)
}

/// The number and the controller at `address`.
fn bound_at(address: Address) -> Option<(usize, Bound)> {
    (0..MAX_HOSTS)
        .filter_map(|index| bound(index).map(|bound| (index, bound)))
        .find(|(_, bound)| bound.host.address == address)
}

/// Makes `now` controller `index`, or none; the one before is let go of
/// once no interrupt handler looks at it any more.
fn set_bound(index: usize, now: Option<Bound>) -> Result<(), &'static str> {
    const NO_MEMORY: &str = "out of memory";
    match HOSTS[index].get() {
        Some(slot) => slot.replace(now).map(drop).map_err(|_| NO_MEMORY),
        None => {
            let slot = RcuCell::new_in(now, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| NO_MEMORY)?;
            HOSTS[index].set(slot).map(drop).map_err(|_| "its number was taken")
        }
    }
}

/// Lane `arg % MAX_LANES` of controller `arg / MAX_LANES` has news.
fn on_interrupt(arg: usize) {
    let Some(slot) = HOSTS.get(arg / MAX_LANES).and_then(Once::get) else { return };
    slot.read(|bound| {
        if let Some(bound) = bound {
            bound.disk.collect(arg % MAX_LANES);
        }
    });
}

/// A lane of a controller as the queue drives it.
pub struct NvmeLane {
    lane: Lane,
    host: Arc<Host, Kmalloc>,
}

impl Controller for NvmeLane {
    fn room(&self, _op: Op, _segments: usize) -> bool {
        self.lane.room()
    }

    fn submit(&mut self, slot: u8, request: &Request<'_>, more: bool) -> Result<(), Error> {
        let op = match request.op {
            Op::Read => radix_nvme::Op::Read,
            Op::Write => radix_nvme::Op::Write,
            Op::WriteThrough => radix_nvme::Op::WriteThrough,
            Op::Flush => radix_nvme::Op::Flush,
            Op::Discard(count) => radix_nvme::Op::Deallocate(count / request.unit),
            Op::Smart(..) | Op::PowerMode | Op::Standby | Op::LinkRest(_) | Op::Query(_) => {
                return Err(Error::Unsupported);
            }
        };
        // The namespace counts in its own blocks, the request in sectors.
        let Request { target, sector, data, unit, .. } = *request;
        let lba_bytes = (unit * radix_block::SECTOR) as u32;
        let block = sector / unit;
        self.lane.submit(slot, op, target, lba_bytes, block, data, !more).map_err(|err| match err {
            radix_nvme::Error::BadRequest => Error::OutOfRange,
            _ => Error::Io,
        })
    }

    fn kick(&mut self) {
        self.lane.ring();
    }

    fn complete(&mut self) -> Option<(u8, Outcome)> {
        let (slot, outcome) = self.lane.complete()?;
        let outcome = match outcome {
            radix_nvme::Outcome::Done => Outcome::Done,
            radix_nvme::Outcome::Failed => Outcome::Failed,
            radix_nvme::Outcome::Retry => Outcome::Retry,
        };
        Some((slot, outcome))
    }

    fn why(&self, slot: u8) -> Option<&'static str> {
        if self.lane.dead() {
            return Some("the controller is gone");
        }
        let status = self.lane.status(slot);
        (!status.worked()).then(|| status.describe())
    }

    fn reset(lanes: &mut [Part<NvmeLane>]) -> bool {
        let Some(host) = lanes.first().map(|lane| lane.host.clone()) else { return false };
        match restart(&host, lanes) {
            Ok(()) => warn!(
                "Disk: {}: a request went unanswered for 30 s; the controller was reset, and \
                 what was in flight goes again",
                host.name
            ),
            Err(why) => warn!(
                "Disk: {}: a request went unanswered for 30 s, and the controller did not come \
                 back from a reset ({why}): its disks are gone, and their requests fail",
                host.name
            ),
        }
        true
    }

    fn health(disk: &Disk<NvmeLane>, _target: u32, page: &mut Page) -> Result<Health, Error> {
        let host = disk.controller(|lane| lane.host.clone()).ok_or(Error::Io)?;
        let mut log = [0u8; command::LOG_HEALTH_SIZE];
        let mut nvme = host.nvme.lock();
        if let Err(err) = nvme.health(&mut queue::delay, &mut log) {
            warn!("Disk: {}: its health log could not be read: {err}", host.name);
            return Err(Error::Io);
        }
        let identity = *nvme.identity();
        drop(nvme);
        let bytes = page.bytes_mut();
        bytes[..log.len()].copy_from_slice(&log);
        // Then the limits it gives for its temperature, after the log.
        bytes[512..514].copy_from_slice(&identity.warning_kelvin.to_le_bytes());
        bytes[514..516].copy_from_slice(&identity.critical_kelvin.to_le_bytes());
        Ok(Health::Nvme)
    }

    fn self_test(
        disk: &Disk<NvmeLane>,
        _target: u32,
        test: SelfTest,
        page: &mut Page,
    ) -> Result<SelfTestState, Error> {
        let host = disk.controller(|lane| lane.host.clone()).ok_or(Error::Io)?;
        let mut nvme = host.nvme.lock();
        let identity = *nvme.identity();
        if !identity.self_test {
            return Err(Error::Unsupported);
        }
        let code = match test {
            SelfTest::Status => None,
            SelfTest::Short => Some(command::SHORT_SELF_TEST),
            SelfTest::Extended => Some(command::EXTENDED_SELF_TEST),
            SelfTest::Abort => Some(command::ABORT_SELF_TEST),
        };
        if let Some(code) = code
            && let Err(err) = nvme.self_test(&mut queue::delay, code)
        {
            warn!("Disk: {}: its self-test could not be started or aborted: {err}", host.name);
            return Err(Error::Io);
        }
        let mut log = [0u8; command::LOG_SELF_TEST_SIZE];
        if let Err(err) = nvme.self_test_log(&mut queue::delay, &mut log) {
            warn!("Disk: {}: its self-test log could not be read: {err}", host.name);
            return Err(Error::Io);
        }
        page.bytes_mut()[..log.len()].copy_from_slice(&log);
        // The operation that runs, 0 for none, and how far it got.
        let running = log[0] & 0xf != 0;
        let done = (log[1] & 0x7f).min(100);
        Ok(SelfTestState {
            kind: Health::Nvme,
            running,
            percent_left: if running { 100 - done } else { 0 },
            // NVMe holds a short test to two minutes at most.
            minutes: (2, identity.extended_test_minutes),
        })
    }
}

/// Resets controller `host` and makes `lanes`, all of its own, again:
/// what was in flight goes again, if the same controller comes back. If
/// not, the lanes are killed: their requests fail.
fn restart(host: &Host, lanes: &mut [Part<NvmeLane>]) -> Result<(), Why> {
    let delay = &mut queue::delay;
    let mut nvme = host.nvme.lock();
    for lane in lanes.iter_mut() {
        lane.lane.restart();
    }
    let result = nvme.restart(delay).map_err(Why::from).and_then(|()| {
        if lanes.iter().any(|lane| lane.lane.dead()) {
            return Err(Why::Text("it was given up on before"));
        }
        if !nvme.is_the_same(delay) {
            return Err(Why::Text("another controller is in its place"));
        }
        lanes.iter_mut().try_for_each(|lane| Ok(nvme.remake(&mut lane.lane, delay)?))
    });
    if result.is_err() {
        for lane in lanes.iter_mut() {
            lane.lane.kill();
        }
    }
    result
}

/// Sets up the NVMe controller `function` and its namespaces, under the
/// first number free, and counts it in `count`; logs why not if it is not
/// used. Kept out of the frame of `init`'s scan.
#[inline(never)]
pub fn bind(function: &Function, count: &mut usize) {
    let address = function.address();
    match try_bind(function, count, None) {
        Ok(()) => super::set_driver(address, DRIVER),
        Err(why) => {
            super::set_failure(address, DRIVER, &why);
            warn!("Disk: could not set up the NVMe controller at {address}: {why}");
        }
    }
}

/// Sets up the NVMe controller `function` in the domain of the Intel VMD
/// at `vmd` ([`super::vmd`]), as [`bind`] does, but polled: its MSI-X
/// messages would reach the VMD, not a CPU. Its DMA comes from the VMD's
/// address, which the IOMMU sees.
#[inline(never)]
pub fn bind_behind(function: &Function, count: &mut usize, vmd: Address) {
    let address = function.address();
    match try_bind(function, count, Some(vmd)) {
        Ok(()) => super::set_driver(address, DRIVER),
        Err(why) => {
            super::set_failure(address, DRIVER, &why);
            warn!(
                "Disk: could not set up the NVMe controller at {address} behind the VMD at {vmd}: \
                 {why}"
            );
        }
    }
}

/// Why a controller is not used.
enum Why {
    Text(&'static str),
    Nvme(radix_nvme::Error),
}

impl core::fmt::Display for Why {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Why::Text(text) => f.write_str(text),
            Why::Nvme(err) => write!(f, "{err}"),
        }
    }
}

impl From<radix_nvme::Error> for Why {
    fn from(err: radix_nvme::Error) -> Why {
        Why::Nvme(err)
    }
}

impl From<&'static str> for Why {
    fn from(text: &'static str) -> Why {
        Why::Text(text)
    }
}

fn try_bind(function: &Function, count: &mut usize, vmd: Option<Address>) -> Result<(), Why> {
    let index =
        (0..MAX_HOSTS).find(|&index| bound(index).is_none()).ok_or("too many controllers")?;
    function.enable_memory_and_dma();
    let Some(Bar::Memory { address, size, .. }) = function.bar(radix_nvme::BAR) else {
        return Err("its registers (BAR 0) are not in memory".into());
    };
    let regs = usize::try_from(size)
        .ok()
        .and_then(|size| registers(address, size))
        .ok_or("its registers could not be mapped")?;
    let source = vmd.unwrap_or(function.address());
    let mut alloc = |pages: usize| <Arch as Devices>::alloc_dma(source, pages, false);
    let delay = &mut queue::delay;
    let mut nvme = Nvme::new(regs, &mut alloc, delay)?;
    // A lane for each CPU, within the vectors the controller has (one is
    // the admin queue's, which is polled) and the queues it grants.
    let msix = if vmd.is_some() { None } else { MsiX::find(function) };
    let mut wanted = <Arch as Smp>::cpu_count().clamp(1, MAX_LANES);
    if let Some(msix) = msix {
        wanted = wanted.min(usize::from(msix.entries()).saturating_sub(1).max(1));
    }
    let granted = usize::from(nvme.request_queues(wanted as u16, delay)?);
    if nvme.identity().shadow_doorbells {
        let given = shadow_of(function.address(), &mut alloc)
            .ok_or(radix_nvme::Error::NoMemory)
            .and_then(|shadow| nvme.use_shadow(shadow, delay));
        if let Err(err) = given {
            warn!(
                "Disk: nvme{index}: no shadow doorbells ({err}); every doorbell is a register write"
            );
        }
    }
    let vectors = Vectors::give(function, msix, index, granted);
    let vectored = vectors.count;
    let interrupt = vectored > 0;
    let mut name = Name::new();
    let _ = write!(name, "nvme{index}");
    let mut lanes = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    lanes.try_reserve_exact(granted).map_err(|_| "out of memory")?;
    for lane in 0..granted {
        let vector = interrupt.then_some(lane as u16 + 1);
        let made = nvme.lane(lane as u16 + 1, vector, &mut alloc, delay)?;
        let _ = lanes.push_within_capacity(made);
    }
    let identity = *nvme.identity();
    let shadowed = nvme.shadowed();
    let (major, minor, _) = nvme.version();
    let deallocate = if identity.deallocate { u64::from(nvme.deallocate_blocks()) } else { 0 };
    let host = Host {
        nvme: Mutex::new(nvme),
        vectors: Mutex::new(Some(vectors)),
        name: name.clone(),
        address: function.address(),
        left: AtomicBool::new(false),
    };
    let host = Arc::try_new_in(host, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| "out of memory")?;
    let mut parts = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    parts.try_reserve_exact(granted).map_err(|_| "out of memory")?;
    for lane in lanes {
        let part = queue::part(NvmeLane { lane, host: host.clone() }).ok_or("out of memory")?;
        let _ = parts.push_within_capacity(part);
    }
    // What every namespace has; each its own size and blocks.
    let template = Info {
        sectors: 0,
        logical_block: 512,
        block_size: 512,
        read_only: false,
        max_segments: identity.max_pages,
        discard_sectors: deallocate,
        rotational: false,
    };
    let (cache, lanes) = (identity.write_cache, parts.into_iter());
    let disk = Disk::new(lanes, template, cache, true, interrupt, name.clone(), source)
        .ok_or("out of memory")?;
    let disk = Arc::try_new_in(disk, HEAP.with(Flags::MAY_SLEEP)).map_err(|_| "out of memory")?;
    set_bound(index, Some(Bound { host: host.clone(), disk: disk.clone() }))?;
    *count += 1;
    if let Some(msix) = msix.filter(|_| interrupt) {
        msix.unmask_all(function);
    }
    let mut how = TextBuf::<96>::new();
    let _ = match vectored {
        0 => how.write_str("polled"),
        1 => how.write_str("one MSI-X vector"),
        n => write!(how, "an MSI-X vector for each of {n} CPUs"),
    };
    if shadowed {
        let _ = how.write_str(", shadow doorbells");
    }
    if identity.sgls {
        let _ = how.write_str(", scatter gather lists");
    }
    let mut place = TextBuf::<64>::new();
    let _ = write!(place, "{}", function.address());
    if let Some(vmd) = vmd {
        let _ = write!(place, " behind the VMD at {vmd}");
    }
    info!(
        "Disk: {name} is an NVMe {major}.{minor} controller at {place}: {}, firmware {}, \
         {granted} I/O {} of {} commands, {how}",
        identify::trimmed(&identity.model),
        identify::trimmed(&identity.firmware),
        if granted == 1 { "queue" } else { "queues" },
        radix_nvme::DEPTH,
    );
    rest_as_others(&host);
    // The namespaces are listed with the controller's lock held, and
    // added without it: reading a partition table may time out, and the
    // reset that follows takes the lock.
    let mut found = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    found.try_reserve_exact(radix_nvme::MAX_NAMESPACES).map_err(|_| "out of memory")?;
    let listed = host.nvme.lock().namespaces(&mut queue::delay, &mut |id, answer| {
        let _ = found.push_within_capacity((id, answer));
    });
    if let Err(err) = listed {
        warn!("Disk: {name}: could not list its namespaces: {err}");
    }
    for (id, answer) in found {
        add(&host, &disk, &template, &identity, id, answer);
    }
    Ok(())
}

/// The MSI-X vectors of a controller's lanes, given back when it goes, or
/// when its setup fails.
struct Vectors {
    given: [(u32, MsiMessage); MAX_LANES],
    count: usize,
    /// The controller's MSI-X capability and table, while it has vectors.
    table: Option<(MsiX, Mmio)>,
}

impl Vectors {
    /// None, for a controller that is polled.
    const NONE: Vectors = Vectors {
        given: [(0, MsiMessage { address: 0, data: 0 }); MAX_LANES],
        count: 0,
        table: None,
    };

    /// Gives `lanes` lanes of controller `host` MSI-X vectors, lane *k*'s
    /// aimed at CPU *k* and in table entry *k* + 1: every lane one, or
    /// none, since a lane without would wait for its completions until a
    /// thread polled it. They are masked until the controller is set up.
    fn give(function: &Function, msix: Option<MsiX>, host: usize, lanes: usize) -> Vectors {
        let mut vectors = Vectors::NONE;
        let Some(msix) = msix else { return vectors };
        let (bar, offset) = msix.table_location();
        let Some(Bar::Memory { address, .. }) = function.bar(bar) else { return vectors };
        let Some(table) = registers(address + offset, msix.table_len()) else { return vectors };
        for lane in 0..lanes.min(MAX_LANES) {
            let arg = host * MAX_LANES + lane;
            let given = <Arch as Devices>::allocate_interrupt_at(
                function.address(),
                lane,
                on_interrupt,
                arg,
            );
            let Some(given) = given else { return Vectors::NONE };
            vectors.given[lane] = given;
            vectors.count += 1;
        }
        vectors.table = Some((msix, table));
        vectors.write(function);
        vectors
    }

    /// Writes them to `function`'s table, and turns MSI-X on with every
    /// one masked ([`MsiX::unmask_all`]).
    fn write(&self, function: &Function) {
        let Some((msix, table)) = &self.table else { return };
        msix.enable_masked(function);
        for (lane, &(_, message)) in self.given[..self.count].iter().enumerate() {
            msix.set_entry(table, lane as u16 + 1, message);
        }
    }
}

impl Drop for Vectors {
    fn drop(&mut self) {
        for &(vector, _) in &self.given[..self.count] {
            <Arch as Devices>::free_interrupt(vector);
        }
    }
}

/// Adds namespace `id` of `host`, or says why not.
fn add(
    host: &Host,
    disk: &Arc<Disk<NvmeLane>, Kmalloc>,
    template: &Info,
    identity: &identify::Controller,
    id: u32,
    answer: Result<radix_nvme::Namespace, Unusable>,
) {
    let mut name = Name::new();
    let _ = write!(name, "{}n{id}", host.name);
    let namespace = match answer {
        Ok(namespace) => namespace.info,
        Err(why) => {
            let mut text = TextBuf::<64>::new();
            let _ = match why {
                Unusable::BlockSize(0) => text.write_str("its block size is not one it lists"),
                Unusable::BlockSize(size) => {
                    write!(text, "its blocks are {size} bytes, and only 512 to 4096 are supported")
                }
                Unusable::Metadata => text.write_str("its blocks carry metadata"),
                Unusable::Empty => text.write_str("it has no blocks"),
            };
            info!("Disk: {name}: {text}; not used");
            return;
        }
    };
    // Its blocks, and the most a deallocation covers, in sectors.
    let unit = u64::from(namespace.lba_size) / radix_block::SECTOR;
    let Some(sectors) = namespace.blocks.checked_mul(unit) else {
        info!("Disk: {name}: it has more blocks than can be counted; not used");
        return;
    };
    let info = Info {
        sectors,
        logical_block: namespace.lba_size,
        block_size: namespace.block_size,
        read_only: namespace.read_only,
        discard_sectors: template.discard_sectors.saturating_mul(unit),
        ..*template
    };
    let volume = Volume::new(disk.clone(), id, info);
    let Some(Ok(volume)) = volume.map(|v| Arc::try_new_in(v, HEAP.with(Flags::MAY_SLEEP))) else {
        warn!("Disk: out of memory adding {name}");
        return;
    };
    info!(
        "Disk: {name} is an NVMe namespace of {}: {}, {} bytes a block{}{}{}{}",
        Size(info.sectors * radix_block::SECTOR),
        identify::trimmed(&identity.model),
        info.block_size,
        super::sector_note(&info),
        if info.read_only { ", read-only" } else { "" },
        if identity.write_cache { ", write cache" } else { "" },
        if info.discard_sectors > 0 { ", deallocates" } else { "" },
    );
    let device: DeviceRef = volume;
    let ident = Ident {
        model: identity.model,
        serial: super::padded(&identity.serial),
        firmware: identity.firmware,
    };
    register(Entry {
        name: name.clone(),
        device: device.clone(),
        place: None,
        transport: Some("nvme"),
        ident: Some(ident),
    });
    partitions(&name, &device);
}

/// Whether the controllers rest by themselves while they are idle (ADR 1184),
/// which the kernel setting `nvme.idle_power` says. Held while it changes. As
/// it starts, each does as its maker had it do.
static IDLE_REST: Mutex<bool> = Mutex::new(false);

/// Whether the controllers rest while they are idle.
pub fn idle_rest() -> bool {
    *IDLE_REST.lock()
}

/// Has the controllers rest by themselves while they are idle
/// ([`radix_nvme::power`]), or do as their makers had them do. From a thread
/// that may sleep.
pub fn set_idle_rest(rest: bool) {
    let mut now = IDLE_REST.lock();
    if *now == rest {
        return;
    }
    let (mut resting, mut controllers) = (0, 0);
    for bound in (0..MAX_HOSTS).filter_map(bound) {
        let host = &bound.host;
        controllers += 1;
        match host.nvme.lock().set_idle_rest(rest, &mut queue::delay) {
            Ok(rests) => resting += usize::from(rests),
            Err(err) => warn!("Disk: {}: its power saving could not be set: {err}", host.name),
        }
    }
    *now = rest;
    if controllers > 0 {
        info!("Disk: {resting} of {controllers} NVMe controllers rest while they are idle");
    }
}

/// Has the controller `host`, just set up, rest as the others do: it may
/// have come while the machine runs.
#[inline(never)]
fn rest_as_others(host: &Host) {
    // A change of the setting that did not see it ends first.
    let rest = IDLE_REST.lock();
    if *rest && let Err(err) = host.nvme.lock().set_idle_rest(true, &mut queue::delay) {
        warn!("Disk: {}: its power saving could not be set: {err}", host.name);
    }
}

/// Where the controller of the NVMe disk `name` is on PCI.
pub fn address_of(name: &str) -> Option<Address> {
    (0..MAX_HOSTS)
        .filter_map(bound)
        .find(|bound| disks_of(&bound.host).iter().any(|disk| disk.as_str() == name))
        .map(|bound| bound.host.address)
}

/// A disk of the controller at `address` that something uses, if any.
pub fn disk_in_use(address: Address) -> Option<Name> {
    let (_, bound) = bound_at(address)?;
    disks_of(&bound.host).iter().find(|name| super::in_use(name.as_str())).cloned()
}

/// Has the controller at `address` let go of, so that it can be taken out:
/// unless something uses one of its disks, they leave, and it is shut down.
///
/// # Errors
///
/// The disk in use; nothing has changed then.
pub fn let_go(address: Address) -> Result<(), Kept> {
    let Some((index, bound)) = bound_at(address) else { return Ok(()) };
    if let Some(used) = disk_in_use(address) {
        return Err(Kept::InUse(used));
    }
    for name in &disks_of(&bound.host) {
        super::flush(name.as_str());
        super::unregister(name.as_str());
    }
    // The controller stops before the requests of those that still have a
    // disk open fail: it uses their memory until then.
    bound.disk.with_lanes(|lanes| {
        if !bound.host.nvme.lock().let_go(&mut queue::delay) {
            warn!("Disk: {}: the controller did not finish shutting down", bound.host.name);
        }
        kill(lanes);
    });
    leave(index, &bound);
    info!("Disk: {}: let go; it can be taken out", bound.host.name);
    Ok(())
}

/// The controller at `address` is gone: its disks leave, with what was
/// mounted from them, and their requests fail.
pub fn give_up(address: Address) {
    let Some((index, bound)) = bound_at(address) else { return };
    bound.disk.with_lanes(|lanes| {
        bound.host.nvme.lock().forget();
        kill(lanes);
    });
    let disks = disks_of(&bound.host);
    for name in &disks {
        super::unregister(name.as_str());
    }
    leave(index, &bound);
    warn!(
        "Disk: {}: the controller is gone, and {} with it",
        bound.host.name,
        match disks.len() {
            1 => "its disk",
            _ => "its disks",
        }
    );
}

/// Sets the controller `function` up again after its link was reset and
/// its configuration was written back: its interrupts, and its queues with
/// what was in flight. Returns whether it is the same one and runs; if not,
/// its requests fail until [`give_up`].
pub fn revive(function: &Function) -> bool {
    let Some((_, bound)) = bound_at(function.address()) else { return false };
    let host = &bound.host;
    if let Some(vectors) = &*host.vectors.lock() {
        vectors.write(function);
        if let Some((msix, _)) = &vectors.table {
            msix.unmask_all(function);
        }
    }
    let mut result = Err(Why::Text("its queues are not there"));
    bound.disk.with_lanes(|lanes| result = restart(host, lanes));
    match result {
        Ok(()) => {
            warn!(
                "Disk: {}: the controller was set up again after its link was reset, and what \
                 was in flight goes again",
                host.name
            );
            true
        }
        Err(why) => {
            warn!(
                "Disk: {}: the controller did not come back after its link was reset: {why}",
                host.name
            );
            false
        }
    }
}

/// Every request of `lanes`, in flight or to come, fails.
fn kill(lanes: &mut [Part<NvmeLane>]) {
    for lane in lanes {
        lane.lane.kill();
    }
}

/// Controller `index` has left: its number and its interrupts are free.
/// What is left of it goes with the last program that has its disk open.
fn leave(index: usize, bound: &Bound) {
    bound.host.left.store(true, Ordering::Release);
    // Without memory for the empty place it stays there, dead, until the
    // next controller takes its number.
    let _ = set_bound(index, None);
    drop(bound.host.vectors.lock().take());
}

/// The disks that are `host`'s namespaces.
fn disks_of(host: &Host) -> Vec<Name, Kmalloc> {
    let mut disks = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
    super::for_each(|entry| {
        let namespace = entry.name.as_str().strip_prefix(host.name.as_str());
        let whole = entry.place.is_none() && !entry.name.as_str().ends_with(super::UNLOCKED);
        if whole
            && namespace.is_some_and(|rest| rest.starts_with('n'))
            && disks.try_reserve(1).is_ok()
        {
            let _ = disks.push_within_capacity(entry.name.clone());
        }
    });
    disks
}

/// Tells every controller to shut down, once its namespaces' caches are
/// flushed: the machine is about to be powered off or restarted.
pub fn shutdown() {
    for bound in (0..MAX_HOSTS).filter_map(bound) {
        if !bound.host.nvme.lock().shutdown(&mut queue::delay) {
            warn!("Disk: {}: the controller did not finish shutting down", bound.host.name);
        }
        crate::user::power::came_on();
    }
}
