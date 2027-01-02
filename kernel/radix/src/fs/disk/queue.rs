// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The queue a disk's requests go through, whatever drives the disk.
//!
//! A request blocks its thread until the device is done; many threads have
//! requests in flight at once, up to what the device holds. A disk has one
//! *lane* or several, each a part of its driver with its own lock: an
//! NVMe namespace one for each CPU (a submission and completion queue
//! pair, whose interrupt comes to that CPU), an AHCI port or a virtio disk
//! one. A thread's requests go to its CPU's lane, so that threads on
//! different CPUs neither wait for each other's lock nor are woken from
//! another CPU. A request takes one of the lane's [`SLOTS`] slots, whose
//! state is set when the driver hands the request back ([`Disk::collect`],
//! in the lane's interrupt handler, or in the waiting threads of a device
//! with no interrupt); the thread then frees the slot. A thread waiting
//! for its request is named in its slot, so a completion wakes that thread
//! alone, at once, with no look through the scheduler's table of waiters;
//! threads waiting for room are woken only if there are some. A
//! [`Controller`] is
//! the driver's part in a lane: it numbers what it has in flight its own
//! way (descriptor chains, command slots) and says which slot each
//! finished request was.
//!
//! Requests take room by their processes' I/O class and level
//! (radix-process(2)'s `io_priority`, ionice(1)): one takes room only
//! while no more urgent one waits for it, in any lane, the real-time
//! class before best effort, and level 0 before 7 in each; the idle class
//! takes room only while the disk has nothing else to do, or once it has
//! waited a fifth of a second for that, as BFQ has it. A request less
//! urgent than the default goes at the default while its thread holds a
//! lock another thread waits for, as a filesystem's reader holds the
//! filesystem's ([`lent_rank`], ADR 0548). A request the
//! device takes only with nothing else in flight (an AHCI disk's flush or
//! TRIM) holds back those of its rank and below that come after it, so
//! that the device empties for it. Once in flight, every request is the
//! device's alike.
//!
//! While a resource domain has a disk I/O weight other than the default,
//! a request of a volume's takes its turn first: the disk lets up to
//! [`SHARE_DEPTH`] of them go at once and serves those that wait by rank
//! and then in proportion to their domains' weights ([`Shares`], ADR
//! 0476). A domain's rates hold its thread before it gets so far
//! ([`account::keep_to_rates`]).
//!
//! A raw transfer ([`BlockDevice::read_frames`], into memory a program
//! lends), and one of the page cache's or a filesystem's of more than
//! [`MAX_SEGMENTS`], goes in requests of as many segments as the device
//! takes: a virtio disk's take 254 pages, an AHCI disk's 32. A transfer
//! of more goes as several requests, up to [`PARTS`] in flight at once,
//! and the device hears of them together: a controller may hold back the
//! doorbell of a request that has another right behind it
//! ([`Controller::submit`]'s `more`), which lets QEMU's virtio disk merge
//! them into one read or write of its file. Only the first of them waits
//! for room; the others go while there is room, and the thread collects
//! what it started before it waits again, so that threads that each hold
//! some of a lane's slots never wait for one another's. Its thread waits
//! for the last request first: requests tend to end in order, so the
//! earlier ones' completions wake no one. A write whose memory is filled
//! as it goes out ([`BlockDevice::write_filled`], an encrypted volume's) has
//! its next part filled while the device is at work on those before.
//!
//! In a virtual machine, a thread that has its CPU to itself polls for
//! its request before it sleeps, with the device's interrupt off, for as
//! long as the lane's recent waits suggest ([`radix_sched::HaltPoll`]'s
//! rule, learnt from every wait for a request): the sleep and the
//! interrupt that ends it are each an exit to the hypervisor, which cost
//! more there than the device's own time for a small transfer
//! ([`Controller::poll`]; virtio disks). A thread waiting for a device
//! that cannot be polled so sleeps at once ([`Controller::POLLED`]).
//!
//! A request the device fails ends in an I/O error, which the log tells
//! of, with what the controller said of it, for as many requests of a disk
//! as [`radix_klog::Limit`] lets through. One it hands back to go again
//! (another request's error stopped it, or the link was reset) goes again,
//! up to [`TRIES`] times in all. A controller an error stopped is
//! restarted by one of the threads waiting for it: that thread takes
//! every lane's part out of its lock, so that it can sleep while the
//! controller recovers, and puts them back; the interrupt handlers leave
//! the disk alone meanwhile. A request unanswered for [`TIMEOUT_NS`] has
//! the controller reset the same way, if it can be (an AHCI port resets
//! its link, an NVMe controller is disabled and enabled again); a virtio
//! device cannot, and its requests wait on.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write as _;
use core::ops::Range;
use core::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};

use radix_abi::process::{IO_LEVELS, IoClass};
use radix_block::share::{Shares, Ticket};
use radix_block::{
    BlockDevice, Cut, Error, Health, Info, PAGE_SIZE, Page, Segment, SegmentMut, SelfTest,
    SelfTestState, Stats, Write,
};
use radix_hal::{Cpu, CpuLocal, Devices, MAX_CPUS, PciAddress, Timer};
use radix_klog::{Limit, TextBuf, warn};
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sched::HaltPoll;
use radix_sync::{Duty, SpinLock};

use super::{Name, READ_SECTORS, READS, WRITES, WRITTEN_SECTORS, account};
use crate::percpu::{PerCpu, Slot};
use crate::sched::{self, ThreadRef, wait};
use crate::user::posix::priority;
use crate::{Arch, domains};

/// What a disk's own thread does for those who wait for it: it carries out
/// the requests of a USB disk, a floppy disk or an optical disc, and what is
/// asked of such a drive. So it must not take a lock that one of them holds,
/// or only as [`Mutex::try_lock`](radix_sync::Mutex::try_lock) does. For the
/// lock checker, which takes the wait for any disk for a wait for this.
pub(super) static SERVING: Duty = Duty::new();

/// What each CPU has given the disks to do and taken back from them, on a
/// cache line of its own. A thread moved to another CPU as it counts adds to
/// the first one's, which the atomic add keeps right.
struct Traffic {
    /// Requests.
    given: AtomicU64,
    handed_back: AtomicU64,
    /// Work on the controllers themselves ([`InHand`]).
    begun: AtomicU64,
    ended: AtomicU64,
}

impl Traffic {
    const fn new() -> Traffic {
        Traffic {
            given: AtomicU64::new(0),
            handed_back: AtomicU64::new(0),
            begun: AtomicU64::new(0),
            ended: AtomicU64::new(0),
        }
    }
}

static TRAFFIC: PerCpu<Traffic> = PerCpu::new([const { Slot::new(Traffic::new()) }; MAX_CPUS]);

/// How many requests the disks have handed back since the boot, whatever
/// they did and however they ended.
pub fn handed_back() -> u64 {
    // Pairs with the release as each came back: what `in_hand` reads after
    // this holds that request's start too.
    TRAFFIC.iter().map(|cpu| cpu.handed_back.load(Ordering::Acquire)).sum()
}

/// How many requests the disks have in hand now: given to a device or its
/// driver's thread, and not handed back, or work on a controller itself
/// ([`InHand`]). One that starts or ends meanwhile may count, but none that
/// a disk has is left out.
pub fn in_hand() -> u64 {
    let ended: u64 = TRAFFIC.iter().map(|cpu| cpu.ended.load(Ordering::Acquire)).sum();
    let back = handed_back().wrapping_add(ended);
    let given = |cpu: &Traffic| {
        cpu.given.load(Ordering::Relaxed).wrapping_add(cpu.begun.load(Ordering::Relaxed))
    };
    TRAFFIC.iter().map(given).sum::<u64>().wrapping_sub(back)
}

/// What a disk's controller has in hand that goes past the queue, as a
/// command that writes out a RAID controller's cache, or its own reset:
/// in hand as a request is, until this is dropped. That it ended is not
/// counted as a request handed back: a controller that is reset every 30
/// seconds for a request it never answers comes no further.
pub(super) struct InHand;

impl InHand {
    pub(super) fn new() -> InHand {
        TRAFFIC.get(Arch::current_cpu()).begun.fetch_add(1, Ordering::Relaxed);
        InHand
    }
}

impl Drop for InHand {
    fn drop(&mut self) {
        TRAFFIC.get(Arch::current_cpu()).ended.fetch_add(1, Ordering::Release);
    }
}

/// Requests in flight or waiting to be collected, per lane.
pub const SLOTS: usize = 64;
/// The most requests one raw transfer has in flight at once.
pub const PARTS: usize = 16;
/// The most segments a request of the page cache or a filesystem takes
/// as one request, its buffers listed on the stack. One of more, up to
/// [`radix_block::MAX_FRAMES`], goes as a raw transfer does: requests of
/// as many as the device takes, all in flight at once.
pub const MAX_SEGMENTS: usize = 16;
/// How many times a request goes to the device before it fails, when the
/// device keeps handing it back to go again.
pub const TRIES: u32 = 5;
/// How long a request may go unanswered before the controller is reset:
/// the time Linux gives SCSI and ATA disks.
pub const TIMEOUT_NS: u64 = 30_000_000_000;

const FREE: u8 = 0;
/// Taken by a request that is not in flight: between its tries.
const HELD: u8 = 1;
const PENDING: u8 = 2;
const DONE: u8 = 3;
const FAILED: u8 = 4;
const RETRY: u8 = 5;

/// How many ranks of urgency requests have (`posix::priority::io_rank`):
/// the real-time class's levels, the best-effort class's, and idle.
const RANKS: usize = 2 * IO_LEVELS as usize + 1;
/// The idle class's rank, the least urgent.
const IDLE: usize = RANKS - 1;

/// The most requests of a disk's volumes that its shares let go at once
/// while domains have weights ([`Disk::take_turn`]). Weights decide only
/// the order in which requests that wait go, so the depth must be less
/// than the requests the domains that share a disk keep on it: with 32,
/// two services of 16 threads each reading had every request on the disk
/// at once and shared it evenly whatever their weights. Eight keep a disk
/// busy with large requests; small random reads on an NVMe disk, which
/// needs more at once for its fastest, are slower while weights are set.
const SHARE_DEPTH: u32 = 8;

/// What a request does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Reads sectors into the buffers.
    Read,
    /// Writes the buffers to sectors.
    Write,
    /// Writes the buffers to sectors through the device's cache: durable
    /// when done. Only for a controller that says it does
    /// ([`Disk::new`]'s `fua`).
    WriteThrough,
    /// Makes every completed write durable.
    Flush,
    /// Discards this many sectors, at most [`Info::discard_sectors`].
    Discard(u64),
    /// SMART on a SATA disk, with this feature code and this LBA low
    /// register: reads a 512-byte page of its SMART record into the one
    /// buffer, or, with no buffer, starts or aborts a self-test. Only the
    /// AHCI driver and a SCSI lane take it, which sends it to a SATA disk
    /// behind the SCSI layer as ATA PASS-THROUGH(16).
    Smart(u8, u8),
    /// CHECK POWER MODE on a SATA disk, with no buffer: whether it is in
    /// standby, asked without waking it. Only the AHCI driver's
    /// [`Controller::health`] asks for it.
    PowerMode,
    /// STANDBY IMMEDIATE on a SATA disk, with no buffer: it stops its
    /// platters until a request needs them. Other drivers have none.
    Standby,
    /// SET FEATURES on a SATA disk, with no buffer: it puts its link to rest
    /// itself, or no longer. Only [`super::ahci::set_links_rest`] asks for
    /// it.
    LinkRest(bool),
    /// A query of a SCSI disk about itself, which reads its answer into
    /// the one buffer, as many bytes as the buffer holds; or, with no
    /// buffer, starts or aborts a self-test. Only the health of a SCSI disk
    /// ([`super::scsi_health`]) and its self-test ([`super::selftest`])
    /// ask for it.
    Query(radix_scsi::health::Query),
}

/// A request: what it does, to which of the disk's volumes, and the
/// buffers (physical address, length) it reads into or writes from.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    /// What it does.
    pub op: Op,
    /// Which volume: an NVMe namespace's ID; 0 on a disk with one.
    pub target: u32,
    /// Its first sector.
    pub sector: u64,
    /// Its buffers.
    pub data: &'a [(u64, u32)],
    /// The sectors in one of the volume's logical blocks: the request
    /// starts and ends on a block's boundary, and every buffer is whole
    /// blocks, which is how a driver whose disk counts in blocks takes it.
    pub unit: u64,
}

/// How a request ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It worked.
    Done,
    /// The device failed it.
    Failed,
    /// It goes again: an error that was not its own stopped it.
    Retry,
}

/// Whether the device took a request ([`Controller::submit`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Submitted {
    /// It is in flight.
    Started,
    /// It finds no room now, and nothing of it is kept: it waits for a
    /// completion to leave some.
    NoRoom,
}

/// What the queue needs of a disk's driver, in each of its lanes. Every
/// method but [`Controller::recover`] and [`Controller::reset`] runs
/// with the lane's lock held and interrupts off, and must not wait.
pub trait Controller: Send + Sized {
    /// Whether `op` with `segments` buffers finds room now. A driver whose
    /// disks share their adapter's queue leaves this out: the lane's lock is
    /// the disk's own, so another disk may take the room before
    /// [`Controller::submit`] does, which says so itself.
    fn room(&self, _op: Op, _segments: usize) -> bool {
        true
    }

    /// Whether the device takes `op` only with nothing else in flight.
    fn alone(&self, _op: Op) -> bool {
        false
    }

    /// Starts `request` as the lane's `slot`. With `more`, another
    /// request follows at once: the controller may wait to tell the
    /// device until one comes without it, or until [`Controller::kick`].
    /// A request that finds no room is not an error: it goes again when a
    /// completion wakes the lane ([`Disk::collect`], [`Disk::wake_room`]).
    fn submit(&mut self, slot: u8, request: &Request<'_>, more: bool) -> Result<Submitted, Error>;

    /// Tells the device of the requests [`Controller::submit`] held back.
    fn kick(&mut self) {}

    /// Turns the device's interrupt off while `polled`, for threads that
    /// poll [`Controller::complete`] instead, and on again when not; once
    /// on, the next [`Controller::complete`] that finds nothing makes
    /// sure the device interrupts for what it finishes after. Returns
    /// whether the controller can be polled so; one that cannot (the
    /// default) leaves its interrupt as it was.
    fn poll(&mut self, _polled: bool) -> bool {
        false
    }

    /// Whether [`Controller::poll`] can turn the device's interrupt off,
    /// so that a waiter in a virtual machine polls it a while before it
    /// sleeps. A waiter for one that cannot sleeps at once: looking first
    /// finds no more than the interrupt brings, and where the device's
    /// registers are read (AHCI's), each read is a trap to the hypervisor.
    /// A controller that can may leave its interrupt off after the last
    /// poller stops while the device is idle, and turns it on when
    /// [`Controller::poll`] says no thread polls while a request is out:
    /// every thread calls it so before it sleeps.
    const POLLED: bool = false;

    /// The next finished request: its slot and how it ended.
    fn complete(&mut self) -> Option<(u8, Outcome)>;

    /// What the device said of the request in `slot`, which failed or
    /// was handed back, for the log: an NVMe status.
    fn why(&self, _slot: u8) -> Option<&'static str> {
        None
    }

    /// Whether an error stopped the controller, which then takes nothing
    /// until [`Controller::recover`] has run.
    fn stopped(&self) -> bool {
        false
    }

    /// Restarts a stopped controller, given every lane's part in order;
    /// what was in flight comes out of [`Controller::complete`]
    /// afterwards. It may sleep: it runs without the lanes' locks.
    fn recover(_lanes: &mut [Part<Self>]) {}

    /// Resets the controller after a request went unanswered too long,
    /// given every lane's part in order; what was in flight comes out of
    /// [`Controller::complete`] afterwards. False if it cannot be reset.
    /// It may sleep.
    fn reset(_lanes: &mut [Part<Self>]) -> bool {
        false
    }

    /// Reads what `disk`'s device says of its health into `page`, for
    /// its volume `target`, as [`BlockDevice::health`] does. It may
    /// sleep: it runs without the lanes' locks.
    fn health(_disk: &Disk<Self>, _target: u32, _page: &mut Page) -> Result<Health, Error> {
        Err(Error::Unsupported)
    }

    /// Starts or aborts `disk`'s self-test as `test` says, and reads how
    /// it goes and its log into `page`, as [`BlockDevice::self_test`]
    /// does. It may sleep: it runs without the lanes' locks.
    fn self_test(
        _disk: &Disk<Self>,
        _target: u32,
        _test: SelfTest,
        _page: &mut Page,
    ) -> Result<SelfTestState, Error> {
        Err(Error::Unsupported)
    }
}

/// Takes a waiter off [`sched::DISK_WAITERS`] when it goes.
struct Counted;

impl Drop for Counted {
    fn drop(&mut self) {
        sched::DISK_WAITERS.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Takes a request off a count of those waiting when it goes.
struct Waiting<'a>(&'a AtomicU32);

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// A part of a transfer that is in flight, or whose slot is not collected.
#[derive(Clone, Copy, Default)]
struct Sent {
    /// Its slot in the lane.
    slot: usize,
    /// Its first buffer, and the one after its last.
    first: usize,
    end: usize,
    /// Its first sector.
    sector: u64,
}

/// How many sectors `data` (physical address, length) covers.
fn sectors(data: &[(u64, u32)]) -> u64 {
    data.iter().map(|&(_, len)| u64::from(len)).sum::<u64>() / radix_block::SECTOR
}

/// How urgently the running thread's requests are served: by its
/// process's I/O class and level (radix-process(2)'s `io_priority`), or
/// for the kernel's own threads, the middle of best effort.
fn running_rank() -> usize {
    let class = sched::running()
        .and_then(|me| me.user().map(|user| user.process.io_priority()))
        .unwrap_or((IoClass::None.raw(), 0));
    (priority::io_rank(class.0, class.1) as usize).min(IDLE)
}

/// The rank of a process that has set no I/O priority, and of the
/// kernel's own threads: the middle of best effort.
fn default_rank() -> usize {
    priority::io_rank(IoClass::None.raw(), 0) as usize
}

/// How long an idle-class request waits for the disk to be free before it
/// goes as the default rank: BFQ's `BFQ_CL_IDLE_TIMEOUT`, a fifth of a
/// second. A disk that never empties would otherwise shut the idle class
/// out for as long as it is busy (ADR 0548).
const IDLE_GRACE_NS: u64 = 200_000_000;

/// How often a request less urgent than the default looks again, while it
/// waits, whether it has waited out its grace or another thread waits for
/// a lock its thread holds ([`lent_rank`]).
const LOOK_NS: u64 = 10_000_000;

/// The rank a request of `rank` that has waited since `since` goes at now
/// (ADR 0548). A request less urgent than the default goes at the default
/// while its thread holds a lock that another thread waits for: the other
/// waits for the request too, and a filesystem holds its lock while it
/// reads, so an idle-class reader of a busy disk held every other program
/// of the filesystem for as long as the disk was busy. An idle-class one
/// that has waited [`IDLE_GRACE_NS`] goes at the default too.
fn lent_rank(rank: usize, since: u64) -> usize {
    let default = default_rank();
    if rank <= default {
        return rank;
    }
    if rank == IDLE && sched::now_ns().saturating_sub(since) >= IDLE_GRACE_NS {
        return default;
    }
    match sched::running() {
        Some(me) if wait::holds_wanted_lock(&me) => default,
        _ => rank,
    }
}

/// When a request of `rank` that waits looks again at the latest: in
/// [`LOOK_NS`] for one less urgent than the default, whose rank may be
/// lent meanwhile ([`lent_rank`]), and only once woken for the rest.
fn look_again(rank: usize) -> u64 {
    if rank > default_rank() { sched::now_ns().saturating_add(LOOK_NS) } else { u64::MAX }
}

/// Waits `us` microseconds, asleep: for a controller that needs time
/// while it recovers or starts. A thread asked to stop wakes early from
/// its sleeps, so it waits out the rest without sleeping.
pub fn delay(us: u32) {
    let deadline = sched::now_ns() + u64::from(us) * 1_000;
    sched::sleep_until(deadline);
    while sched::now_ns() < deadline {
        Arch::delay_us(10);
    }
}

/// A lane's part of a driver, on the heap: it is moved out of its lane
/// while the controller recovers, and some are large.
pub type Part<C> = Box<C, Kmalloc>;

/// Puts `controller` on the heap as a lane's part; `None` when memory
/// runs out.
pub fn part<C>(controller: C) -> Option<Part<C>> {
    Box::try_new_in(controller, HEAP.with(Flags::MAY_SLEEP)).ok()
}

/// One lane of a disk: a part of its driver with its own lock, request
/// slots and waiting threads.
struct Lane<C> {
    /// The driver's part: `None` while a thread recovers or resets it.
    queue: SpinLock<Option<Part<C>>>,
    /// Each request slot's state.
    requests: [AtomicU8; SLOTS],
    /// Moves on every completion and every slot freed: what threads
    /// waiting for room wait on (the lane's key).
    events: AtomicU64,
    /// How many threads wait for room: with none, a completion or a slot
    /// freed wakes no one.
    room_waiters: AtomicU32,
    /// How many threads poll for their requests: while any do, the
    /// device's interrupt is off ([`Controller::poll`]).
    pollers: AtomicU32,
    /// How long a thread polls before it sleeps, learnt from the lane's
    /// waits ([`HaltPoll`]); 0 until a wait shows polling would pay.
    poll_ns: AtomicU64,
    /// When the lane last handed requests back, and the time before
    /// that: a polled controller's waits are learnt from the gap between
    /// the two, and polling goes on while it stays short, so that a
    /// transfer of several requests that the device takes one at a time
    /// is polled as its requests' waits each would be.
    done_ns: AtomicU64,
    before_ns: AtomicU64,
}

/// A disk: the device's driver, in one lane or one for each CPU, and the
/// requests waiting for it.
pub struct Disk<C> {
    lanes: Vec<Lane<C>, Kmalloc>,
    /// The thread waiting for each slot's request, which its completion
    /// wakes ([`Disk::wait_for`]): each lane's [`SLOTS`] in turn.
    sleepers: Vec<SpinLock<Option<ThreadRef>>, Kmalloc>,
    /// Room for every lane's part while a thread recovers or resets the
    /// controller, with no lock held: taken out, then put back.
    spare: SpinLock<Vec<Part<C>, Kmalloc>>,
    /// How many requests wait for room, by rank, in every lane.
    waiting: [AtomicU32; RANKS],
    /// How many of them the device takes only alone, and wait for it to
    /// empty, by rank.
    lone: [AtomicU32; RANKS],
    /// The domains' turns while some have weights ([`Disk::take_turn`]).
    shares: SpinLock<Shares>,
    /// An error stopped the controller: a waiting thread is to recover it.
    attention: AtomicBool,
    /// A thread has the controller out to recover or reset it.
    recovering: AtomicBool,
    /// The limit on the failures the log tells of.
    failures: Limit,
    info: Info,
    /// The most segments a request of a raw transfer takes: the
    /// controller's own limit, not [`MAX_SEGMENTS`].
    raw_segments: usize,
    /// Whether it has a write cache for flushes to empty.
    write_cache: bool,
    /// Whether it writes through its cache itself ([`Op::WriteThrough`]).
    fua: bool,
    /// Whether its completions raise an interrupt; otherwise waiters poll.
    interrupt: bool,
    /// Its name, for the log.
    name: Name,
    /// Its controller's place on PCI: behind an IOMMU, the controller
    /// reaches a request's buffers only while it is in flight. `None` for
    /// one that is not on PCI, Hyper-V's, whose host reaches memory past
    /// any IOMMU.
    source: Option<PciAddress>,
}

impl<C: Controller> Disk<C> {
    /// The disk `name` that `lanes` drive, one lane each (on the heap,
    /// [`part`]), of the controller at `source` (`None` off PCI): what it
    /// is, whether it has a write cache and writes through it, and whether its
    /// completions raise an interrupt that calls [`Disk::collect`].
    /// `None` when memory runs out.
    pub fn new(
        lanes: impl ExactSizeIterator<Item = Part<C>>,
        info: Info,
        write_cache: bool,
        fua: bool,
        interrupt: bool,
        name: Name,
        source: impl Into<Option<PciAddress>>,
    ) -> Option<Disk<C>> {
        let source = source.into();
        let count = lanes.len().max(1);
        let mut built = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
        built.try_reserve_exact(count).ok()?;
        for controller in lanes {
            let lane = Lane {
                queue: SpinLock::new(Some(controller)),
                requests: [const { AtomicU8::new(FREE) }; SLOTS],
                events: AtomicU64::new(0),
                room_waiters: AtomicU32::new(0),
                pollers: AtomicU32::new(0),
                poll_ns: AtomicU64::new(0),
                done_ns: AtomicU64::new(0),
                before_ns: AtomicU64::new(0),
            };
            built.push_within_capacity(lane).ok()?;
        }
        if built.is_empty() {
            return None;
        }
        let mut sleepers = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
        sleepers.try_reserve_exact(built.len() * SLOTS).ok()?;
        for _ in 0..built.len() * SLOTS {
            sleepers.push_within_capacity(SpinLock::new(None)).ok()?;
        }
        let mut spare = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
        spare.try_reserve_exact(count).ok()?;
        Some(Disk {
            lanes: built,
            sleepers,
            spare: SpinLock::new(spare),
            waiting: [const { AtomicU32::new(0) }; RANKS],
            lone: [const { AtomicU32::new(0) }; RANKS],
            shares: SpinLock::new(Shares::new(SHARE_DEPTH)?),
            attention: AtomicBool::new(false),
            recovering: AtomicBool::new(false),
            failures: Limit::new(),
            info: Info { max_segments: radix_block::MAX_FRAMES, ..info },
            raw_segments: info.max_segments.max(1),
            write_cache,
            fua,
            interrupt,
            name,
            source,
        })
    }

    /// The lane of the CPU this runs on.
    fn here(&self) -> usize {
        <Arch as CpuLocal>::current_cpu() % self.lanes.len()
    }

    fn key(&self, lane: usize) -> usize {
        core::ptr::from_ref::<Lane<C>>(&self.lanes[lane]) as usize
    }

    /// Wakes every thread waiting for room in `lane`, if one does.
    fn wake(&self, lane: usize) {
        let this = &self.lanes[lane];
        // Both sequentially consistent, as the waiter's count and its look
        // at `events` are: either it sees the move, or this sees it count.
        this.events.fetch_add(1, Ordering::SeqCst);
        if this.room_waiters.load(Ordering::SeqCst) > 0 {
            wait::wake_all(self.key(lane));
        }
    }

    /// Wakes the threads waiting for room in every lane: for a driver
    /// whose disks share their device's queue, when another disk's request
    /// ended and left room there (a virtio SCSI adapter's).
    pub fn wake_room(&self) {
        for lane in 0..self.lanes.len() {
            self.wake(lane);
        }
    }

    /// Wakes the thread waiting for the request in `slot` of `lane`, if
    /// one is named there. It wakes it through the slot's reference, under
    /// the slot's lock, which the thread takes to leave the slot before it
    /// goes on: a reference of the interrupt handler's own could outlive
    /// the thread's others and free the thread in the handler
    /// ([`sched::ThreadRef`]).
    fn wake_slot(&self, lane: usize, slot: usize) {
        if let Some(thread) = self.sleepers[lane * SLOTS + slot].lock_irq().as_ref() {
            sched::wake(thread);
        }
    }

    /// Wakes the threads waiting in every lane, for room or for their
    /// requests.
    fn wake_every_lane(&self) {
        for (lane, this) in self.lanes.iter().enumerate() {
            self.wake(lane);
            for (slot, request) in this.requests.iter().enumerate() {
                if request.load(Ordering::Acquire) != FREE {
                    self.wake_slot(lane, slot);
                }
            }
        }
    }

    /// Takes the requests the driver has handed back in `lane`, notes an
    /// error that stopped it, and wakes the threads waiting there. Runs
    /// in the lane's interrupt handler, and in waiting threads when the
    /// device has no interrupt; leaves a controller being recovered alone.
    /// Returns whether it took any.
    pub fn collect(&self, lane: usize) -> bool {
        let Some(this) = self.lanes.get(lane) else { return false };
        let mut ended = 0u64;
        let mut stopped = false;
        {
            let mut handed_back = 0;
            let mut queue = this.queue.lock_irq();
            let Some(controller) = queue.as_mut() else { return false };
            while let Some((slot, outcome)) = controller.complete() {
                let state = match outcome {
                    Outcome::Done => DONE,
                    Outcome::Failed => FAILED,
                    Outcome::Retry => RETRY,
                };
                if let Some(request) = this.requests.get(usize::from(slot)) {
                    handed_back += u64::from(request.load(Ordering::Relaxed) == PENDING);
                    request.store(state, Ordering::Release);
                    ended |= 1 << slot;
                }
            }
            if handed_back != 0 {
                TRAFFIC.this().handed_back.fetch_add(handed_back, Ordering::Release);
            }
            if controller.stopped() && !self.attention.load(Ordering::Relaxed) {
                self.attention.store(true, Ordering::Release);
                stopped = true;
            }
        }
        if C::POLLED && ended != 0 {
            let before = this.done_ns.swap(sched::now_ns(), Ordering::Relaxed);
            this.before_ns.store(before, Ordering::Relaxed);
        }
        if stopped {
            // A thread in any lane may be the one to recover it.
            self.wake_every_lane();
        } else if ended != 0 {
            let mut left = ended;
            while left != 0 {
                let slot = left.trailing_zeros() as usize;
                left &= left - 1;
                self.wake_slot(lane, slot);
            }
            // The device has room again.
            self.wake(lane);
        }
        ended != 0
    }

    /// Recovers a controller an error stopped or, with `reset`, resets
    /// one that left a request unanswered. Another thread at it already
    /// does it for both.
    fn attend(&self, reset: bool) {
        if self.recovering.swap(true, Ordering::AcqRel) {
            return;
        }
        self.work_on(|lanes| {
            if lanes.iter().any(|part| part.stopped()) {
                C::recover(lanes);
            } else if reset && !C::reset(lanes) {
                warn!("Disk: {}: a request has gone unanswered for 30 s", self.name);
            }
        });
    }

    /// Whether an error stopped the controller, and no thread is at it
    /// yet.
    pub fn needs_attention(&self) -> bool {
        self.attention.load(Ordering::Acquire)
    }

    /// Recovers a controller an error stopped, for a driver's own thread:
    /// a disk no thread waits for has none to see to it.
    pub fn attend_if_stopped(&self) {
        if self.needs_attention() {
            self.attend(false);
        }
    }

    /// Its name.
    pub fn name(&self) -> &Name {
        &self.name
    }

    /// Runs `work` on the controller, given every lane's part in order,
    /// once no thread recovers or resets it: a driver's own, when the
    /// controller was let go, is gone, or had its link reset. It may sleep;
    /// requests wait meanwhile, and those `work` ends are collected after.
    pub fn with_lanes(&self, work: impl FnOnce(&mut [Part<C>])) {
        while self.recovering.swap(true, Ordering::AcqRel) {
            sched::sleep_ns(LOOK_NS);
        }
        self.work_on(work);
    }

    /// Runs `work` with every lane's part out of its lock, so that it may
    /// sleep, for the thread that set `recovering`, which ends with it.
    fn work_on(&self, work: impl FnOnce(&mut [Part<C>])) {
        // For the end of the machine: a controller may take two minutes to
        // come back, with every request handed back to go again.
        let _in_hand = InHand::new();
        self.attention.store(false, Ordering::Release);
        let mut taken = core::mem::replace(
            &mut *self.spare.lock_irq(),
            Vec::new_in(HEAP.with(Flags::MAY_SLEEP)),
        );
        for lane in &self.lanes {
            if let Some(controller) = lane.queue.lock_irq().take() {
                // Room for every lane was reserved when the disk was made.
                let _ = taken.push_within_capacity(controller);
            }
        }
        if taken.len() == self.lanes.len() {
            work(&mut taken);
        }
        // Back where they were taken from, the last first: each lane's own
        // part.
        for lane in self.lanes.iter().rev() {
            let mut queue = lane.queue.lock_irq();
            if queue.is_none() {
                *queue = taken.pop();
            }
        }
        *self.spare.lock_irq() = taken;
        self.recovering.store(false, Ordering::Release);
        for lane in 0..self.lanes.len() {
            // A thread that stopped polling while the part was out could
            // not turn the interrupt back on.
            self.set_polled(lane);
            self.collect(lane);
        }
        // Those waiting for room find it again, whatever was collected.
        self.wake_every_lane();
    }

    /// Waits in `lane` until `condition` holds, an error needs a thread
    /// to recover the controller, or the clock passes `deadline_ns`:
    /// asleep on `key` until an interrupt, or polling the device without
    /// one. Returns whether `condition` holds.
    fn wait(
        &self,
        lane: usize,
        key: usize,
        deadline_ns: u64,
        condition: impl Fn() -> bool,
    ) -> bool {
        // Counted in the load averages while it waits, as on Linux.
        sched::DISK_WAITERS.fetch_add(1, Ordering::Relaxed);
        let _counted = Counted;
        let woken = || condition() || self.attention.load(Ordering::Acquire);
        if self.interrupt {
            if C::POLLED {
                // Its interrupt on for what it waits for, as no one may poll.
                self.set_polled(lane);
                self.collect(lane);
            }
            wait::wait_until_or_timeout(key, "disk", deadline_ns, woken);
        } else {
            while !woken() && sched::now_ns() < deadline_ns {
                self.collect(lane);
                if !woken() {
                    sched::yield_now();
                }
            }
        }
        condition()
    }

    /// Turns `lane`'s interrupt off while threads poll it, on when none
    /// do, as its count of pollers says under the lane's lock: whichever
    /// of two threads changing the count takes the lock last sets what the
    /// count is then. Returns whether the controller can be polled; with
    /// its part out for recovery, it is set when put back.
    fn set_polled(&self, lane: usize) -> bool {
        let this = &self.lanes[lane];
        let mut queue = this.queue.lock_irq();
        let Some(controller) = queue.as_mut() else { return false };
        controller.poll(this.pollers.load(Ordering::Acquire) > 0)
    }

    /// Polls `lane` until `ended` holds, with the device's interrupt off,
    /// only in a virtual machine (`virtualized`), for a controller that can be polled
    /// ([`Controller::POLLED`]) and while no other thread wants this CPU
    /// (`sched::cpu_to_itself`): for at most the lane's learnt time since
    /// the device last handed a request back, so that it goes on while
    /// the device finishes the requests of a transfer one after another.
    /// Turns the interrupt back on before it returns, as every waiter for
    /// such a controller does before it sleeps, and collects what
    /// finished meanwhile. Returns whether `ended` holds.
    fn poll_for(&self, lane: usize, ended: &impl Fn() -> bool, virtualized: bool) -> bool {
        if !C::POLLED {
            return false;
        }
        let this = &self.lanes[lane];
        let limit = this.poll_ns.load(Ordering::Relaxed);
        if virtualized && limit != 0 && sched::cpu_to_itself() {
            let started = sched::now_ns();
            this.pollers.fetch_add(1, Ordering::AcqRel);
            if self.set_polled(lane) {
                loop {
                    self.collect(lane);
                    let since = this.done_ns.load(Ordering::Relaxed).max(started);
                    if ended()
                        || self.attention.load(Ordering::Acquire)
                        || sched::now_ns() >= since.saturating_add(limit)
                        || !sched::cpu_to_itself()
                    {
                        break;
                    }
                    core::hint::spin_loop();
                }
            }
            this.pollers.fetch_sub(1, Ordering::AcqRel);
        }
        self.set_polled(lane);
        // What finished as the interrupt came back on.
        self.collect(lane);
        ended()
    }

    /// Learns from a wait for a request in `lane` that began at
    /// `started_ns` and just ended how long the next should poll
    /// ([`HaltPoll::record`]: a wait within the limit keeps it, one past
    /// it doubles it, one too long for polling to pay halves it). For a
    /// polled controller the wait counts from the lane's completion
    /// before, if that came later: the last of a transfer's requests that
    /// the device takes one at a time waited only that long.
    fn learn(&self, lane: usize, started_ns: u64) {
        let this = &self.lanes[lane];
        let from = started_ns.max(this.before_ns.load(Ordering::Relaxed));
        let mut poll = HaltPoll::with_limit(this.poll_ns.load(Ordering::Relaxed));
        poll.record(sched::now_ns().saturating_sub(from), true);
        this.poll_ns.store(poll.limit_ns(), Ordering::Relaxed);
    }

    /// Waits until the request in `slot` of `lane` is handed back, as
    /// [`Disk::wait`] does: asleep, named in the slot for the completion
    /// to wake, when the device raises an interrupt, after polling for it
    /// a while in a virtual machine ([`Disk::poll_for`]). Returns whether
    /// it was handed back.
    fn wait_for(&self, lane: usize, slot: usize, deadline_ns: u64) -> bool {
        let this = &self.lanes[lane];
        let request = &this.requests[slot];
        let ended = || request.load(Ordering::Acquire) != PENDING;
        let me = if self.interrupt { sched::current() } else { None };
        let Some(me) = me else {
            return self.wait(lane, self.key(lane), deadline_ns, ended);
        };
        sched::DISK_WAITERS.fetch_add(1, Ordering::Relaxed);
        let _counted = Counted;
        let virtualized = Arch::virtualized();
        let started = if virtualized { sched::now_ns() } else { 0 };
        if !ended() && self.poll_for(lane, &ended, virtualized) {
            if virtualized {
                self.learn(lane, started);
            }
            return true;
        }
        // Named under the lock that the completion takes once it has set
        // the slot, and the slot looked at after: either the completion
        // finds this thread named, or this finds the slot set.
        let sleeper = &self.sleepers[lane * SLOTS + slot];
        *sleeper.lock_irq() = Some(me);
        while !ended() && !self.attention.load(Ordering::Acquire) && sched::now_ns() < deadline_ns {
            sched::block_until(deadline_ns, "disk");
        }
        *sleeper.lock_irq() = None;
        if virtualized && ended() {
            self.learn(lane, started);
        }
        ended()
    }

    /// What the threads waiting for their turn sleep on.
    fn shares_key(&self) -> usize {
        core::ptr::from_ref(&self.shares) as usize
    }

    /// Waits for the turn of the running thread's request of `pages`
    /// pages, of rank `rank`, while a domain has a disk I/O weight other
    /// than the default (ADR 0476): up to [`SHARE_DEPTH`] go at once, and
    /// those that wait go by rank, then in proportion to their domains'
    /// weights, level by level down the tree ([`Shares`]), at the rank the
    /// request is lent while it waits ([`lent_rank`]). The wait counts in
    /// the domain's wait time. Returns the turn, to give back once the
    /// request is done ([`Disk::turn_done`]); `None` when the request goes
    /// as it comes: no domain has a weight, or all of
    /// [`radix_block::share::SHARES`] are in use and none is for a domain
    /// above it.
    fn take_turn(&self, rank: usize, pages: u64) -> Option<Ticket> {
        if !domains::io_weighted() {
            return None;
        }
        let me = sched::running()?;
        let domain = me.domain();
        let start = sched::now_ns();
        let mut rank = lent_rank(rank, start);
        let mut ticket = self.shares.lock_irq().arrive(domain.io_path(), rank as u8)?;
        let cost = Shares::cost(pages, self.info.rotational);
        let mut waited = false;
        let turn = loop {
            let mut shares = self.shares.lock_irq();
            if shares.may_go(ticket) {
                shares.go(ticket, cost);
                let more = shares.next_may_go();
                drop(shares);
                if more {
                    wait::wake_all(self.shares_key());
                }
                break Some(ticket);
            }
            drop(shares);
            waited = true;
            // Taken under the waiters' table, never the other way round.
            wait::wait_until_or_timeout(self.shares_key(), "disk turn", look_again(rank), || {
                self.shares.lock_irq().may_go(ticket)
            });
            // Lent a rank meanwhile: the request waits again at that one.
            let lent = lent_rank(rank, start);
            if lent != rank {
                rank = lent;
                let mut shares = self.shares.lock_irq();
                shares.leave(ticket);
                let next = shares.arrive(domain.io_path(), rank as u8);
                drop(shares);
                // Its leaving may let another go.
                wait::wake_all(self.shares_key());
                match next {
                    Some(next) => ticket = next,
                    // No share is free: it goes as if no weight were set.
                    None => break None,
                }
            }
        };
        if waited {
            domain.count_disk_wait(sched::now_ns().saturating_sub(start), 0);
        }
        turn
    }

    /// Gives back the turn of a request that is done
    /// ([`Disk::take_turn`]), and wakes those that wait for one.
    fn turn_done(&self, turn: Option<Ticket>) {
        let Some(ticket) = turn else { return };
        let mut shares = self.shares.lock_irq();
        shares.done(ticket);
        let waiting = shares.waiting();
        drop(shares);
        if waiting {
            wait::wake_all(self.shares_key());
        }
    }

    /// Whether a request of rank `rank` may take room now: no more urgent
    /// one waits for it, and for the idle class, no other request waits or
    /// is in flight in any lane, as Linux's idle class is served only when
    /// the disk is otherwise idle. A request that waits looks again at the
    /// rank it is lent ([`lent_rank`]).
    fn may_go(&self, rank: usize) -> bool {
        let others = |range: Range<usize>| {
            self.waiting[range].iter().any(|count| count.load(Ordering::Acquire) > 0)
        };
        if rank < IDLE {
            return !others(0..rank);
        }
        !others(0..IDLE) && self.empty()
    }

    /// Whether a request that goes out alone, of rank `rank` or more
    /// urgent, waits for the device to empty: then those of rank `rank`
    /// wait behind it.
    fn held_back(&self, rank: usize) -> bool {
        self.lone[..=rank].iter().any(|count| count.load(Ordering::Acquire) > 0)
    }

    /// Takes room for `request` in `lane` and starts it, in slot `held`
    /// (a request that goes again) or a free one; returns the slot. With
    /// `more`, another request follows at once ([`Controller::submit`]).
    /// One that goes again had its turn: it waits for no more urgent one,
    /// which may be waiting for the very slot it holds.
    fn issue(
        &self,
        lane: usize,
        rank: usize,
        held: Option<usize>,
        request: &Request<'_>,
        more: bool,
    ) -> Result<usize, Error> {
        // One that waits ends with a slot, or an error.
        self.start(lane, rank, held, request, more, true)?.ok_or(Error::Io)
    }

    /// Starts the next part of a transfer whose earlier parts hold slots
    /// in `lane` and have not been collected: only if there is room now,
    /// and `None` if not, when the caller collects what it holds before it
    /// waits for more. A thread that waited for room while holding slots
    /// could deadlock with others doing the same: between them they hold
    /// every slot, each waiting for one that only a waiter frees, as
    /// sixteen threads reading a SATA disk raw, 1 MiB at a time, did.
    fn issue_if_room(
        &self,
        lane: usize,
        rank: usize,
        request: &Request<'_>,
        more: bool,
    ) -> Result<Option<usize>, Error> {
        self.start(lane, rank, None, request, more, false)
    }

    /// [`Disk::issue`], and with `waits` false, [`Disk::issue_if_room`].
    fn start(
        &self,
        lane: usize,
        rank: usize,
        held: Option<usize>,
        request: &Request<'_>,
        more: bool,
        waits: bool,
    ) -> Result<Option<usize>, Error> {
        let this = &self.lanes[lane];
        let since = sched::now_ns();
        let mut rank = lent_rank(rank, since);
        self.waiting[rank].fetch_add(1, Ordering::AcqRel);
        let mut waiting = Waiting(&self.waiting[rank]);
        let mut lone = None;
        let slot = loop {
            let seen = this.events.load(Ordering::Acquire);
            if self.attention.load(Ordering::Acquire) {
                self.attend(false);
                continue;
            }
            let first = self.may_go(rank) && (lone.is_some() || !self.held_back(rank));
            if held.is_some() || first {
                let mut queue = this.queue.lock_irq();
                if let Some(controller) = queue.as_mut()
                    && !controller.stopped()
                {
                    let free = held.or_else(|| {
                        this.requests.iter().position(|r| r.load(Ordering::Acquire) == FREE)
                    });
                    if let Some(slot) = free {
                        if controller.room(request.op, request.data.len())
                            && controller.submit(slot as u8, request, more)? == Submitted::Started
                        {
                            this.requests[slot].store(PENDING, Ordering::Release);
                            TRAFFIC.this().given.fetch_add(1, Ordering::Relaxed);
                            break Some(slot);
                        }
                        if waits && lone.is_none() && controller.alone(request.op) {
                            self.lone[rank].fetch_add(1, Ordering::AcqRel);
                            lone = Some(Waiting(&self.lone[rank]));
                        }
                    }
                }
            }
            // No room, or a more urgent request comes first, or the
            // controller is being recovered: wait for a completion, or a
            // slot freed, once the device knows of what was held back
            // for it; or, for a part that may not wait, say so.
            if !waits {
                break None;
            }
            self.kick(lane);
            let room = || this.events.load(Ordering::SeqCst) != seen;
            this.room_waiters.fetch_add(1, Ordering::SeqCst);
            self.wait(lane, self.key(lane), look_again(rank), room);
            this.room_waiters.fetch_sub(1, Ordering::Relaxed);
            // Lent a rank meanwhile: the request waits again at that one,
            // counted there, and holds back no one at its old rank.
            let lent = lent_rank(rank, since);
            if lent != rank {
                rank = lent;
                lone = None;
                self.waiting[rank].fetch_add(1, Ordering::AcqRel);
                waiting = Waiting(&self.waiting[rank]);
            }
        };
        drop(lone);
        drop(waiting);
        if self.waiting.iter().any(|count| count.load(Ordering::Acquire) > 0) {
            // Less urgent requests waited for this one, in any lane:
            // there may be room for them too.
            self.wake_every_lane();
        }
        Ok(slot)
    }

    /// Waits for the request in `slot` of `lane` to be handed back:
    /// recovers the controller if an error stops it meanwhile, and resets
    /// it if the request goes unanswered too long.
    fn finish(&self, lane: usize, slot: usize) {
        SERVING.awaited();
        let mut deadline = sched::now_ns().saturating_add(TIMEOUT_NS);
        loop {
            if self.wait_for(lane, slot, deadline) {
                return;
            }
            if self.attention.load(Ordering::Acquire) {
                self.attend(false);
            } else if sched::now_ns() >= deadline {
                self.attend(true);
                deadline = sched::now_ns().saturating_add(TIMEOUT_NS);
            }
        }
    }

    /// Tells the device of the requests held back for it in `lane`.
    fn kick(&self, lane: usize) {
        if let Some(controller) = self.lanes[lane].queue.lock_irq().as_mut() {
            controller.kick();
        }
    }

    /// Frees `slot` of `lane`, and wakes those waiting there for one. An
    /// idle-class request waits for every lane to be empty, not only its
    /// own ([`Disk::may_go`]), so the request that leaves the disk empty
    /// wakes the waiters of every lane: on an NVMe namespace, whose lanes
    /// are its CPUs', an idle-class read waiting in one CPU's lane slept
    /// on while the requests that held it back ended in another's, and
    /// went only when something else of its own CPU's came by.
    fn free(&self, lane: usize, slot: usize) {
        self.lanes[lane].requests[slot].store(FREE, Ordering::SeqCst);
        self.wake(lane);
        if self.waiting[IDLE].load(Ordering::SeqCst) > 0 && self.empty() {
            self.wake_room();
        }
    }

    /// Whether no request is in flight in any lane. Sequentially
    /// consistent, as [`Disk::free`]'s store is: of two lanes freeing their
    /// last requests at once, one sees the other's free and wakes the idle
    /// class's waiters.
    fn empty(&self) -> bool {
        self.lanes.iter().all(|lane| lane.requests.iter().all(|r| r.load(Ordering::SeqCst) == FREE))
    }

    /// Calls `f` with the driver's part in the first lane, under its
    /// lock: for what the device answers as a whole. `None` while a
    /// thread recovers or resets it.
    pub(super) fn controller<R>(&self, f: impl FnOnce(&C) -> R) -> Option<R> {
        self.lanes.first()?.queue.lock_irq().as_deref().map(f)
    }

    /// [`Disk::controller`], for what changes how the device works.
    pub(super) fn controller_mut<R>(&self, f: impl FnOnce(&mut C) -> R) -> Option<R> {
        self.lanes.first()?.queue.lock_irq().as_deref_mut().map(f)
    }

    /// Carries out `request` in this CPU's lane and waits for it, again
    /// as long as the device hands it back to go again, up to [`TRIES`]
    /// times.
    pub(super) fn request(&self, request: &Request<'_>) -> Result<(), Error> {
        self.reaching(core::slice::from_ref(request), || {
            let (lane, rank) = (self.here(), running_rank());
            let slot = self.issue(lane, rank, None, request, false)?;
            self.settle(lane, rank, slot, request)
        })
    }

    /// Runs `transfer` with the buffers of `requests` mapped for the
    /// controller, which behind an IOMMU reaches nothing else of memory
    /// but its own (ADR 0164); they are taken back once it is done.
    fn reaching(
        &self,
        requests: &[Request<'_>],
        transfer: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        // A controller that is not on PCI (Hyper-V's) reaches memory past
        // any IOMMU.
        let Some(source) = self.source else { return transfer() };
        for (at, request) in requests.iter().enumerate() {
            if !request.data.is_empty() && !<Arch as Devices>::map_dma(source, request.data) {
                for request in &requests[..at] {
                    <Arch as Devices>::unmap_dma(source, request.data);
                }
                return Err(Error::NoMemory);
            }
        }
        let result = transfer();
        for request in requests.iter().filter(|request| !request.data.is_empty()) {
            <Arch as Devices>::unmap_dma(source, request.data);
        }
        result
    }

    /// Carries out a transfer of any number of buffers as requests of as
    /// many as the device takes, up to [`PARTS`] of them in flight at
    /// once in this CPU's lane, and waits for every one: each goes again
    /// as [`Disk::request`] has it. Returns only once the device is done
    /// with every buffer, whatever failed.
    fn request_all(&self, request: &Request<'_>) -> Result<(), Error> {
        self.reaching(core::slice::from_ref(request), || self.request_parts(request))
    }

    /// [`Disk::request_all`], with the buffers mapped. The first part of
    /// each window waits for room; the rest go only while there is room,
    /// and the window ends at the first that finds none
    /// ([`Disk::issue_if_room`]).
    fn request_parts(&self, request: &Request<'_>) -> Result<(), Error> {
        let (lane, rank) = (self.here(), running_rank());
        let most = self.raw_segments;
        let buffers = request.data;
        let mut result = Ok(());
        let mut at = request.sector;
        // The first buffer that no part has carried yet.
        let mut next = 0;
        while next < buffers.len() {
            let mut parts = [Sent::default(); PARTS];
            let mut issued = 0;
            while issued < PARTS && next < buffers.len() {
                let end = (next + most).min(buffers.len());
                let more = issued + 1 < PARTS && end < buffers.len();
                let part = Request { sector: at, data: &buffers[next..end], ..*request };
                let started = if issued == 0 {
                    self.issue(lane, rank, None, &part, more).map(Some)
                } else {
                    self.issue_if_room(lane, rank, &part, more)
                };
                match started {
                    Ok(Some(slot)) => parts[issued] = Sent { slot, first: next, end, sector: at },
                    Ok(None) => break,
                    Err(err) => {
                        result = Err(err);
                        break;
                    }
                }
                issued += 1;
                at += sectors(part.data);
                next = end;
            }
            self.kick(lane);
            let settled = self.settle_parts(lane, rank, request, &parts[..issued]);
            result.and(settled)?;
        }
        Ok(())
    }

    /// Waits for each of `parts` of `request` to end, as [`Disk::settle`]
    /// does, and returns an error if one failed. The last first: the others
    /// have likely ended by then.
    fn settle_parts(
        &self,
        lane: usize,
        rank: usize,
        request: &Request<'_>,
        parts: &[Sent],
    ) -> Result<(), Error> {
        let mut result = Ok(());
        for sent in parts.iter().rev() {
            let part = Request {
                sector: sent.sector,
                data: &request.data[sent.first..sent.end],
                ..*request
            };
            let settled = self.settle(lane, rank, sent.slot, &part);
            result = result.and(settled);
        }
        result
    }

    /// Carries out a write as [`Disk::request_all`] does whose buffers
    /// `fill` fills, a part as `cut` has them at a time. The device is told
    /// of each part as soon as it is filled, and is at work on it while the
    /// next is filled. A device that takes no such part as one request gets
    /// smaller ones. Returns only once the device is done with every buffer,
    /// whatever failed.
    fn request_filled(
        &self,
        request: &Request<'_>,
        cut: Cut,
        fill: &mut dyn FnMut(Range<usize>),
    ) -> Result<(), Error> {
        let (lane, rank) = (self.here(), running_rank());
        // Each part is one request; a power of two, as [`Cut`] says.
        let at_once = cut.at_once.min(1 << self.raw_segments.ilog2());
        let turns = cut.turns.min(PARTS);
        // The parts in flight, the oldest first.
        let mut parts = [Sent::default(); PARTS];
        let mut in_flight = 0;
        let mut result = Ok(());
        let (mut next, mut sector) = (0, request.sector);
        while next < request.data.len() {
            if in_flight == turns {
                result = self.end_parts(lane, rank, request, &parts[..1]);
                parts.copy_within(1..in_flight, 0);
                in_flight -= 1;
                if result.is_err() {
                    break;
                }
            }
            let end = (next + at_once).min(request.data.len());
            fill(next..end);
            radix_hw::device_barrier();
            let part = Request { sector, data: &request.data[next..end], ..*request };
            let mut started = self.start_part(lane, rank, &part, in_flight == 0);
            if let Ok(None) = started {
                // It waits for room only once it holds none itself.
                let ended = self.end_parts(lane, rank, request, &parts[..in_flight]);
                in_flight = 0;
                started = ended.and_then(|()| self.start_part(lane, rank, &part, true));
            }
            match started.and_then(|slot| slot.ok_or(Error::Io)) {
                Ok(slot) => parts[in_flight] = Sent { slot, first: next, end, sector },
                Err(err) => {
                    result = Err(err);
                    break;
                }
            }
            in_flight += 1;
            sector += sectors(part.data);
            next = end;
        }
        result.and(self.end_parts(lane, rank, request, &parts[..in_flight]))
    }

    /// Starts the filled `part` in `lane`, as [`Disk::issue`] does if it
    /// `waits` and else as [`Disk::issue_if_room`]. Behind an IOMMU it is
    /// mapped for the controller ([`Disk::reaching`]) from now, and not
    /// before it was filled, until [`Disk::end_parts`]: the controller sees
    /// neither what the memory held before nor how it is filled again.
    fn start_part(
        &self,
        lane: usize,
        rank: usize,
        part: &Request<'_>,
        waits: bool,
    ) -> Result<Option<usize>, Error> {
        if let Some(source) = self.source
            && !<Arch as Devices>::map_dma(source, part.data)
        {
            return Err(Error::NoMemory);
        }
        let started = self.start(lane, rank, None, part, false, waits);
        if !matches!(started, Ok(Some(_))) {
            self.unmap(part.data);
        }
        started
    }

    /// [`Disk::settle_parts`] for `parts`, one after another in `request`,
    /// that [`Disk::start_part`] started.
    fn end_parts(
        &self,
        lane: usize,
        rank: usize,
        request: &Request<'_>,
        parts: &[Sent],
    ) -> Result<(), Error> {
        let (Some(first), Some(last)) = (parts.first(), parts.last()) else { return Ok(()) };
        let result = self.settle_parts(lane, rank, request, parts);
        self.unmap(&request.data[first.first..last.end]);
        result
    }

    /// Takes `data` back from the controller, which is done with it.
    fn unmap(&self, data: &[(u64, u32)]) {
        if let Some(source) = self.source {
            <Arch as Devices>::unmap_dma(source, data);
        }
    }

    /// Carries out `requests`, up to [`PARTS`] of them in flight at once in
    /// this CPU's lane, the device told of each window of them together,
    /// and waits for every one, as [`Disk::request_all`] does its parts.
    fn request_many(&self, requests: &[Request<'_>]) -> Result<(), Error> {
        self.reaching(requests, || self.request_windows(requests))
    }

    /// [`Disk::request_many`], with the buffers mapped, in windows as
    /// [`Disk::request_parts`] has them.
    fn request_windows(&self, requests: &[Request<'_>]) -> Result<(), Error> {
        let (lane, rank) = (self.here(), running_rank());
        let mut result = Ok(());
        // The first request not yet carried.
        let mut next = 0;
        while next < requests.len() {
            let window = &requests[next..requests.len().min(next + PARTS)];
            let mut slots = [0usize; PARTS];
            let mut issued = 0;
            for (i, request) in window.iter().enumerate() {
                let more = i + 1 < window.len();
                let started = if i == 0 {
                    self.issue(lane, rank, None, request, more).map(Some)
                } else {
                    self.issue_if_room(lane, rank, request, more)
                };
                match started {
                    Ok(Some(slot)) => slots[i] = slot,
                    Ok(None) => break,
                    Err(err) => {
                        result = Err(err);
                        break;
                    }
                }
                issued += 1;
            }
            self.kick(lane);
            // The last first: the others have likely ended by then.
            for (request, &slot) in window.iter().zip(&slots[..issued]).rev() {
                let settled = self.settle(lane, rank, slot, request);
                if result.is_ok() {
                    result = settled;
                }
            }
            result?;
            next += issued;
        }
        Ok(())
    }

    /// Waits for `request`, in `slot` of `lane`, to end, sending it again
    /// while the device hands it back to go again, up to [`TRIES`] times
    /// in all; frees the slot.
    fn settle(
        &self,
        lane: usize,
        rank: usize,
        mut slot: usize,
        request: &Request<'_>,
    ) -> Result<(), Error> {
        let requests = &self.lanes[lane].requests;
        let mut tries = 1;
        loop {
            self.finish(lane, slot);
            match requests[slot].load(Ordering::Acquire) {
                DONE => break,
                RETRY if tries < TRIES => {
                    tries += 1;
                    requests[slot].store(HELD, Ordering::Release);
                    slot = match self.issue(lane, rank, Some(slot), request, false) {
                        Ok(slot) => slot,
                        Err(err) => {
                            self.free(lane, slot);
                            return Err(err);
                        }
                    };
                }
                _ => {
                    self.failed(lane, slot, request, tries);
                    self.free(lane, slot);
                    return Err(Error::Io);
                }
            }
        }
        self.free(lane, slot);
        let sectors = sectors(request.data);
        let (count, moved) = match request.op {
            Op::Read => (&READS, &READ_SECTORS),
            Op::Write | Op::WriteThrough => (&WRITES, &WRITTEN_SECTORS),
            _ => return Ok(()),
        };
        count.fetch_add(1, Ordering::Relaxed);
        moved.fetch_add(sectors, Ordering::Relaxed);
        Ok(())
    }

    /// Tells the log of `request`, in `slot` of `lane`, which failed
    /// after `tries` tries, unless it has told of too many just before.
    fn failed(&self, lane: usize, slot: usize, request: &Request<'_>, tries: u32) {
        if !self.failures.take(sched::now_ns()) {
            return;
        }
        let why = self.lanes[lane]
            .queue
            .lock_irq()
            .as_ref()
            .and_then(|controller| controller.why(slot as u8));
        let mut volume = Name::new();
        let _ = write!(volume, "{}", self.name);
        if request.target != 0 {
            let _ = write!(volume, "n{}", request.target);
        }
        let mut what = TextBuf::<64>::new();
        let _ = match request.op {
            Op::Read | Op::Write | Op::WriteThrough | Op::Discard(_) => {
                let (op, count) = match request.op {
                    Op::Read => ("read", sectors(request.data)),
                    Op::Discard(count) => ("discard", count),
                    _ => ("write", sectors(request.data)),
                };
                write!(what, "a {op} of {count} sectors from sector {}", request.sector)
            }
            Op::Flush => what.write_str("a flush"),
            Op::Smart(..) => what.write_str("a SMART command"),
            Op::PowerMode => what.write_str("a check of the power mode"),
            Op::Standby => what.write_str("a standby"),
            Op::LinkRest(_) => what.write_str("a change of its link's power saving"),
            Op::Query(_) => what.write_str("a question about the disk"),
        };
        let mut after = TextBuf::<16>::new();
        if tries > 1 {
            let _ = write!(after, " after {tries} tries");
        }
        warn!("Disk: {volume}: {what} failed{after}: {}", why.unwrap_or("an I/O error"));
    }
}

/// What a disk serves as a block device: the whole of it, or one of its
/// namespaces, all through the disk's lanes.
pub struct Volume<C> {
    disk: Arc<Disk<C>, Kmalloc>,
    /// Its ID in the requests.
    target: u32,
    info: Info,
    counters: Counters,
    /// Where the last session of a disc of several starts, in sectors
    /// ([`BlockDevice::last_session`]).
    last_session: u64,
}

/// What a volume has done ([`Stats`]), counted as its calls end: a call
/// that moves many buffers at once is one request, or one for each write
/// of [`BlockDevice::write_all`]. Each of the disk's lanes counts what
/// its CPU starts and ends on a cache line of its own, as Linux's
/// per-CPU counts do, so that CPUs doing I/O at once never share one.
struct Counters {
    lanes: Vec<LaneCounts, Kmalloc>,
    busy_ns: AtomicU64,
    /// When `busy_ns` was last brought up to date.
    stamp: AtomicU64,
}

/// One lane's counts. `in_flight` goes up where a request starts and down
/// where it ends, which may be another CPU's lane: only the sum counts.
#[repr(align(64))]
struct LaneCounts {
    requests: [AtomicU64; 4],
    sectors: [AtomicU64; 4],
    ns: [AtomicU64; 4],
    in_flight: AtomicU64,
}

/// How long `busy_ns` goes before it is brought up to date again: a
/// millisecond, as Linux's jiffy at 1000 Hz.
const BUSY_TICK_NS: u64 = 1_000_000;

impl Counters {
    /// Counts for `lanes` lanes; `None` when memory runs out.
    fn new(lanes: usize) -> Option<Counters> {
        let mut counts = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
        counts.try_reserve_exact(lanes).ok()?;
        for _ in 0..lanes {
            let lane = LaneCounts {
                requests: [const { AtomicU64::new(0) }; 4],
                sectors: [const { AtomicU64::new(0) }; 4],
                ns: [const { AtomicU64::new(0) }; 4],
                in_flight: AtomicU64::new(0),
            };
            counts.push_within_capacity(lane).ok()?;
        }
        Some(Counters { lanes: counts, busy_ns: AtomicU64::new(0), stamp: AtomicU64::new(0) })
    }

    /// The requests in flight, in every lane.
    fn in_flight(&self) -> u64 {
        self.lanes
            .iter()
            .fold(0u64, |sum, lane| sum.wrapping_add(lane.in_flight.load(Ordering::Relaxed)))
    }

    /// Adds the time since the stamp to `busy_ns` if a request is in
    /// flight, as Linux's `update_io_ticks` does, at most once a
    /// [`BUSY_TICK_NS`]. The stamp only moves on, so that two CPUs never
    /// count the same time.
    fn tick(&self, now: u64) {
        if now < self.stamp.load(Ordering::Relaxed).saturating_add(BUSY_TICK_NS) {
            return;
        }
        let stamp = self.stamp.fetch_max(now, Ordering::Relaxed);
        if now > stamp && self.in_flight() > 0 {
            self.busy_ns.fetch_add(now - stamp, Ordering::Relaxed);
        }
    }

    /// Runs `f` from `lane`, counted as `requests` of `kind` ([`Stats::READ`]
    /// and the rest) moving `sectors` sectors.
    fn count<R>(
        &self,
        lane: usize,
        kind: usize,
        requests: u64,
        sectors: u64,
        f: impl FnOnce() -> R,
    ) -> R {
        let started = sched::now_ns();
        self.tick(started);
        let here = &self.lanes[lane % self.lanes.len()];
        here.in_flight.fetch_add(1, Ordering::Relaxed);
        let result = f();
        let now = sched::now_ns();
        self.tick(now);
        here.in_flight.fetch_sub(1, Ordering::Relaxed);
        here.requests[kind].fetch_add(requests, Ordering::Relaxed);
        here.sectors[kind].fetch_add(sectors, Ordering::Relaxed);
        let took = now.saturating_sub(started).saturating_mul(requests);
        here.ns[kind].fetch_add(took, Ordering::Relaxed);
        result
    }

    fn stats(&self) -> Stats {
        // The time of what is in flight now counts too, as on Linux.
        self.tick(sched::now_ns());
        let mut stats = Stats { in_flight: self.in_flight(), ..Stats::default() };
        for lane in &self.lanes {
            for kind in 0..4 {
                stats.requests[kind] += lane.requests[kind].load(Ordering::Relaxed);
                stats.sectors[kind] += lane.sectors[kind].load(Ordering::Relaxed);
                stats.ns[kind] += lane.ns[kind].load(Ordering::Relaxed);
            }
        }
        stats.busy_ns = self.busy_ns.load(Ordering::Relaxed);
        stats
    }
}

/// The 512-byte sectors of `buffers`.
fn sectors_of(buffers: impl Iterator<Item = u64>) -> u64 {
    buffers.sum::<u64>() / radix_block::SECTOR
}

impl<C: Controller> Volume<C> {
    /// The block device for volume `target` of `disk`: its whole for a
    /// disk with one (target 0), or one of an NVMe controller's
    /// namespaces, which `info` says what it is. Its requests take as many
    /// segments as the disk's do. `None` when memory runs out.
    pub fn new(disk: Arc<Disk<C>, Kmalloc>, target: u32, info: Info) -> Option<Self> {
        // A discard of the most sectors is whole blocks too.
        let unit = info.unit();
        let discard_sectors = info.discard_sectors / unit * unit;
        let info = Info { max_segments: disk.info.max_segments, discard_sectors, ..info };
        let counters = Counters::new(disk.lanes.len())?;
        Some(Volume { disk, target, info, counters, last_session: 0 })
    }

    /// The volume of a disc of several sessions, the last of which starts
    /// at sector `sector` (ADR 0431).
    pub fn with_last_session(self, sector: u64) -> Self {
        Volume { last_session: sector, ..self }
    }

    /// Runs `f`, counted ([`Counters::count`]) in this CPU's lane.
    fn counted<R>(&self, kind: usize, requests: u64, sectors: u64, f: impl FnOnce() -> R) -> R {
        self.counters.count(self.disk.here(), kind, requests, sectors, f)
    }

    /// Runs `f`, which moves `sectors` sectors in `requests` requests, in
    /// its turn among the domains that share the disk
    /// ([`Disk::take_turn`]), counted ([`Volume::counted`]) from when it
    /// has its turn.
    fn served<R>(&self, kind: usize, requests: u64, sectors: u64, f: impl FnOnce() -> R) -> R {
        let pages = (sectors * radix_block::SECTOR).div_ceil(PAGE_SIZE as u64);
        let turn = self.disk.take_turn(running_rank(), pages);
        let result = self.counted(kind, requests, sectors, f);
        self.disk.turn_done(turn);
        result
    }

    /// Flushes after `writes`, done with `result`, if one of them was to
    /// be durable and the disk has no forced unit access.
    fn flush_after(&self, writes: &[Write<'_>], result: Result<(), Error>) -> Result<(), Error> {
        result?;
        if !self.disk.fua && writes.iter().any(|w| w.through) {
            return self.flush();
        }
        Ok(())
    }

    /// Carries out `op` from `sector` with `data`, as [`Disk::request`].
    fn request(&self, op: Op, sector: u64, data: &[(u64, u32)]) -> Result<(), Error> {
        let unit = self.info.unit();
        self.disk.request(&Request { op, target: self.target, sector, data, unit })
    }

    /// Writes `segments` from `sector`, as `op`.
    fn write_as(&self, op: Op, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        if self.info.read_only {
            return Err(Error::ReadOnly);
        }
        let lengths = segments.iter().map(|s| (s.offset, s.len));
        let Info { sectors, max_segments, .. } = self.info;
        radix_block::check(sectors, self.info.unit(), max_segments, sector, lengths)?;
        radix_hw::device_barrier();
        let buffers = segments.iter().map(|s| (s.page.phys() + s.offset as u64, s.len as u32));
        let moved = sectors_of(segments.iter().map(|s| s.len as u64));
        self.served(Stats::WRITE, 1, moved, || self.transfer(op, sector, buffers))
    }

    /// Writes `frames`, lent for the request, from `sector`, as `carry` does,
    /// held to the domains' rates and counted.
    fn write_lent(
        &self,
        sector: u64,
        frames: &[(u64, u32)],
        carry: impl FnOnce(&Request<'_>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if self.info.read_only {
            return Err(Error::ReadOnly);
        }
        let unit = self.info.unit();
        radix_block::check_frames(self.info.sectors, unit, sector, frames)?;
        let request = Request { op: Op::Write, target: self.target, sector, data: frames, unit };
        let moved = sectors_of(frames.iter().map(|f| u64::from(f.1)));
        account::keep_to_rates(true, moved * radix_block::SECTOR, 1);
        self.served(Stats::WRITE, 1, moved, || carry(&request))?;
        account::count(true, moved * radix_block::SECTOR, 1);
        Ok(())
    }

    /// Carries out `op` from `sector` with `buffers`: as one request when
    /// they are at most [`MAX_SEGMENTS`], and otherwise as a transfer of
    /// requests of as many as the device takes, all in flight at once
    /// ([`Disk::request_all`]), which QEMU's virtio disk merges again.
    fn transfer(
        &self,
        op: Op,
        sector: u64,
        mut buffers: impl ExactSizeIterator<Item = (u64, u32)>,
    ) -> Result<(), Error> {
        let count = buffers.len();
        if count == 1 {
            // A page, as the block cache reads, without the array below on
            // the stack: a mount reads its trees this deep in the kernel's.
            let buffer = buffers.next().unwrap_or_default();
            return self.request(op, sector, &[buffer]);
        }
        if count <= MAX_SEGMENTS {
            return self.request_few(op, sector, buffers);
        }
        let mut data = Vec::new_in(HEAP.with(Flags::MAY_SLEEP));
        data.try_reserve_exact(count).map_err(|_| Error::NoMemory)?;
        for buffer in buffers {
            // Room was made above.
            let _ = data.push_within_capacity(buffer);
        }
        let unit = self.info.unit();
        self.disk.request_all(&Request { op, target: self.target, sector, data: &data, unit })
    }

    /// [`Self::transfer`] of up to [`MAX_SEGMENTS`] `buffers`, as one
    /// request, with their array in a frame of its own.
    #[inline(never)]
    fn request_few(
        &self,
        op: Op,
        sector: u64,
        buffers: impl ExactSizeIterator<Item = (u64, u32)>,
    ) -> Result<(), Error> {
        let count = buffers.len();
        let mut data = [(0u64, 0u32); MAX_SEGMENTS];
        for (slot, buffer) in data.iter_mut().zip(buffers) {
            *slot = buffer;
        }
        self.request(op, sector, &data[..count])
    }
}

impl<C: Controller> BlockDevice for Volume<C> {
    fn info(&self) -> Info {
        self.info
    }

    fn last_session(&self) -> u64 {
        self.last_session
    }

    fn read(&self, sector: u64, segments: &mut [SegmentMut<'_>]) -> Result<(), Error> {
        let lengths = segments.iter().map(|s| (s.offset, s.len));
        let Info { sectors, max_segments, .. } = self.info;
        radix_block::check(sectors, self.info.unit(), max_segments, sector, lengths)?;
        let buffers = segments.iter().map(|s| (s.page.phys() + s.offset as u64, s.len as u32));
        let moved = sectors_of(segments.iter().map(|s| s.len as u64));
        account::keep_to_rates(false, moved * radix_block::SECTOR, 1);
        self.served(Stats::READ, 1, moved, || self.transfer(Op::Read, sector, buffers))?;
        account::count(false, moved * radix_block::SECTOR, 1);
        for segment in segments.iter_mut() {
            let (offset, len) = (segment.offset, segment.len);
            radix_hw::device_wrote(&mut segment.page.bytes_mut()[offset..offset + len]);
        }
        Ok(())
    }

    fn write(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        self.write_as(Op::Write, sector, segments)
    }

    fn write_through(&self, sector: u64, segments: &[Segment<'_>]) -> Result<(), Error> {
        if self.disk.fua {
            return self.write_as(Op::WriteThrough, sector, segments);
        }
        self.write_as(Op::Write, sector, segments)?;
        self.flush()
    }

    fn read_frames(&self, sector: u64, frames: &[(u64, u32)]) -> Result<(), Error> {
        let unit = self.info.unit();
        radix_block::check_frames(self.info.sectors, unit, sector, frames)?;
        let request = Request { op: Op::Read, target: self.target, sector, data: frames, unit };
        let moved = sectors_of(frames.iter().map(|f| u64::from(f.1)));
        account::keep_to_rates(false, moved * radix_block::SECTOR, 1);
        self.served(Stats::READ, 1, moved, || self.disk.request_all(&request))?;
        account::count(false, moved * radix_block::SECTOR, 1);
        radix_hw::device_barrier();
        Ok(())
    }

    fn write_frames(&self, sector: u64, frames: &[(u64, u32)]) -> Result<(), Error> {
        radix_hw::device_barrier();
        self.write_lent(sector, frames, |request| self.disk.request_all(request))
    }

    fn write_filled(
        &self,
        sector: u64,
        frames: &[(u64, u32)],
        cut: Cut,
        fill: &mut dyn FnMut(Range<usize>),
    ) -> Result<(), Error> {
        self.write_lent(sector, frames, |request| self.disk.request_filled(request, cut, fill))
    }

    /// Has every write in flight at once ([`Disk::request_many`]); one of
    /// more than [`MAX_SEGMENTS`] goes on its own. Those `through` are
    /// written with forced unit access, or flushed once all are done.
    fn write_all(&self, writes: &[Write<'_>]) -> Result<(), Error> {
        if self.info.read_only {
            return Err(Error::ReadOnly);
        }
        let Info { sectors, max_segments, .. } = self.info;
        let unit = self.info.unit();
        let mut count = 0;
        for write in writes {
            let lengths = write.segments.iter().map(|s| (s.offset, s.len));
            radix_block::check(sectors, unit, max_segments, write.sector, lengths)?;
            count += write.segments.len();
        }
        if writes.len() < 2 || writes.iter().any(|w| w.segments.len() > MAX_SEGMENTS) {
            let mut result = Ok(());
            for write in writes {
                let op = if write.through && self.disk.fua { Op::WriteThrough } else { Op::Write };
                let done = self.write_as(op, write.sector, write.segments);
                if result.is_ok() {
                    result = done;
                }
            }
            return self.flush_after(writes, result);
        }
        let flags = HEAP.with(Flags::MAY_SLEEP);
        let mut data = Vec::new_in(flags);
        data.try_reserve_exact(count).map_err(|_| Error::NoMemory)?;
        let mut requests = Vec::new_in(flags);
        requests.try_reserve_exact(writes.len()).map_err(|_| Error::NoMemory)?;
        radix_hw::device_barrier();
        for segment in writes.iter().flat_map(|w| w.segments) {
            // Room was made above.
            let _ = data.push_within_capacity((
                segment.page.phys() + segment.offset as u64,
                segment.len as u32,
            ));
        }
        let mut at = 0;
        for write in writes {
            let op = if write.through && self.disk.fua { Op::WriteThrough } else { Op::Write };
            let part = &data[at..at + write.segments.len()];
            at += write.segments.len();
            let request =
                Request { op, target: self.target, sector: write.sector, data: part, unit };
            let _ = requests.push_within_capacity(request);
        }
        let moved = sectors_of(writes.iter().flat_map(|w| w.segments).map(|s| s.len as u64));
        let result = self
            .served(Stats::WRITE, writes.len() as u64, moved, || self.disk.request_many(&requests));
        self.flush_after(writes, result)
    }

    fn flush(&self) -> Result<(), Error> {
        if !self.disk.write_cache {
            // Without a write cache, a write that returned is durable.
            return Ok(());
        }
        self.counted(Stats::FLUSH, 1, 0, || self.request(Op::Flush, 0, &[]))
    }

    fn stand_by(&self) -> Result<(), Error> {
        if !self.info.rotational {
            return Err(Error::Unsupported);
        }
        self.request(Op::Standby, 0, &[])
    }

    fn health(&self, page: &mut Page) -> Result<Health, Error> {
        C::health(&self.disk, self.target, page)
    }

    fn self_test(&self, test: SelfTest, page: &mut Page) -> Result<SelfTestState, Error> {
        C::self_test(&self.disk, self.target, test, page)
    }

    fn discard(&self, sector: u64, count: u64) -> Result<(), Error> {
        radix_block::check_discard(self.info.sectors, self.info.unit(), sector, count)?;
        if self.info.read_only {
            return Err(Error::ReadOnly);
        }
        if self.info.discard_sectors == 0 {
            return Err(Error::Unsupported);
        }
        self.counted(Stats::DISCARD, 1, count, || {
            let (mut at, end) = (sector, sector + count);
            while at < end {
                let n = (end - at).min(self.info.discard_sectors);
                self.request(Op::Discard(n), at, &[])?;
                at += n;
            }
            Ok(())
        })
    }

    fn stats(&self) -> Option<Stats> {
        Some(self.counters.stats())
    }
}
