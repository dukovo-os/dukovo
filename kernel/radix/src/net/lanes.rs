// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A network card's lanes: receive queues that a thread each empties, on a
//! CPU of its own (ADR 0675).
//!
//! A card that spreads the frames it receives over several queues has an
//! interrupt for each, at the CPU of the lane's thread: `net0-rx0`,
//! `net0-rx1` and on. The thread takes the frames, checks them and joins
//! those that follow one another ([`Gather`]), without the stack's lock, and
//! hands them over in batches. Then it polls the stack itself if no other
//! thread has it, or wakes the card's thread, `net0`, to do so. The stack
//! gives a batch back once it has read it.
//!
//! A thread has no batches at first. It makes one whenever it has none to
//! write to, up to [`BATCHES`], so that a card with little to receive takes
//! little memory. With that many, the stack does not keep up: the thread
//! waits for one to come back, and the card drops what its queue has no
//! room for.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt::Write;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use radix_hal::{Devices, Smp};
use radix_hw::pci::{Bar, Function, MsiX};
use radix_hw::{Mmio, MsiMessage};
use radix_klog::{TextBuf, error};
use radix_mm::Kmalloc;
use radix_net::{LARGE, Taken};
use radix_nic::{Lane, Spread};
use radix_packet::{BATCHES, Batch, Fifo, Gather};
use radix_sched::MAX_CPUS;
use radix_sync::{Mutex, Once, SpinLock};

use super::{Interface, MAX_CARDS, forever, kmalloc};
use crate::Arch;
use crate::sched::{self, Options, Policy, ThreadRef};

/// The most frames a thread takes before it hands them over.
const ROUND: u64 = 64;
/// The longest frame any card takes, with room to spare: Intel's 10 gigabit
/// ones take 9,728 bytes.
const LONGEST: usize = 9_728;
/// How many batches the stack reads in one poll, so that whoever polls it
/// gets back to work of its own.
const BUDGET: usize = 16;
/// How long a thread that has no batch waits, if none comes back, until it
/// asks for memory again.
const RETRY_NS: u64 = 100_000_000;

type BatchBox = Box<Batch, Kmalloc>;

/// The lanes there are, `Spread::MOST` places for each card, for their
/// interrupts and threads to find.
static PLACES: [SpinLock<Option<Arc<Side, Kmalloc>>>; MAX_CARDS * Spread::MOST] =
    [const { SpinLock::new(None) }; MAX_CARDS * Spread::MOST];

/// A lane, as its thread shares it with the stack.
struct Side {
    /// Its number, and the lanes of its card that have batches ready, a bit
    /// each.
    number: usize,
    waiting: Arc<AtomicU32, Kmalloc>,
    /// The driver's part, until the thread takes it.
    lane: Mutex<Option<Box<dyn Lane, Kmalloc>>>,
    thread: Once<ThreadRef>,
    /// The interface to feed, set once it is there; none if the card could
    /// not be set up, and the thread ends.
    interface: Once<Option<&'static Interface>>,
    handover: SpinLock<Handover>,
    frames: AtomicU64,
    dropped: AtomicU64,
}

/// A lane's batches on their way: to the stack, and back.
struct Handover {
    ready: Fifo<BatchBox, BATCHES>,
    read: Fifo<BatchBox, BATCHES>,
    /// Whether the thread waits for one to come back.
    starved: bool,
}

impl Side {
    fn new(number: usize, waiting: Arc<AtomicU32, Kmalloc>) -> Side {
        let handover = Handover { ready: Fifo::new(), read: Fifo::new(), starved: false };
        Side {
            number,
            waiting,
            lane: Mutex::new(None),
            thread: Once::new(),
            interface: Once::new(),
            handover: SpinLock::new(handover),
            frames: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
        }
    }

    /// Says what the thread is to feed, and starts it.
    fn start(&self, interface: Option<&'static Interface>) {
        let _ = self.interface.set(interface);
        if let Some(thread) = self.thread.get() {
            sched::release(thread);
        }
    }

    /// Hands the stack what `gather` has ready, and takes back what the
    /// stack has read: whether anything waits for the stack.
    fn exchange(&self, gather: &mut Gather<BatchBox>) -> bool {
        let mut handover = self.handover.lock();
        while let Some(batch) = gather.next_ready() {
            // A lane has no more batches than there is room for.
            let _ = handover.ready.push(batch);
        }
        while let Some(batch) = handover.read.pop() {
            let _ = gather.give(batch);
        }
        let waits = !handover.ready.is_empty();
        if waits {
            self.waiting.fetch_or(1 << self.number, Ordering::Relaxed);
        }
        waits
    }

    /// Whether the thread has to wait for a batch to come back: it is woken
    /// when one does.
    fn starve(&self) -> bool {
        let mut handover = self.handover.lock();
        handover.starved = handover.read.is_empty();
        handover.starved
    }

    /// Takes the first batch that is ready.
    fn pop(&self) -> Option<BatchBox> {
        let mut handover = self.handover.lock();
        let batch = handover.ready.pop();
        if handover.ready.is_empty() {
            self.waiting.fetch_and(!(1 << self.number), Ordering::Relaxed);
        }
        batch
    }

    /// Gives `batch` back, which the stack has read. With its lock held.
    fn give_back(&self, batch: BatchBox) {
        let starved = {
            let mut handover = self.handover.lock();
            let _ = handover.read.push(batch);
            core::mem::take(&mut handover.starved)
        };
        if starved && let Some(thread) = self.thread.get() {
            sched::lazily(|| {
                sched::wake(thread);
            });
        }
    }
}

/// A card's lanes, as its stack takes packets from them.
pub struct Lanes {
    /// The card's number.
    index: usize,
    sides: Vec<Arc<Side, Kmalloc>, Kmalloc>,
    /// Those that have batches ready, a bit each.
    waiting: Arc<AtomicU32, Kmalloc>,
    /// How many have their driver's part.
    given: usize,
    /// The vectors of the rest of the card, and of the lanes.
    vectors: [Option<u32>; Spread::MOST + 1],
    /// The batch being read, and the number of its lane.
    reading: Option<(usize, BatchBox)>,
    /// The lane whose batch was the last, or is being read.
    last: usize,
    /// How many batches may still be read before the next flush.
    budget: usize,
}

/// The CPUs for lanes, in their order: one of each core, then the rest. A
/// card's NUMA node is not known yet when it is set up.
fn cpus() -> impl Iterator<Item = usize> {
    let online = sched::online();
    let core = |cpu: usize| Arch::cpu_place(cpu).map(|at| (at.package, at.core));
    let first =
        move |cpu: usize| !(0..cpu).any(|other| online.contains(other) && core(other) == core(cpu));
    let all = move || (0..MAX_CPUS).filter(move |&cpu| online.contains(cpu));
    all().filter(move |&cpu| first(cpu)).chain(all().filter(move |&cpu| !first(cpu)))
}

impl Lanes {
    /// Lanes for the card `function`, numbered `index`, whose driver can
    /// have `most` of them: an MSI-X vector and a thread each. `None` if
    /// there would be only one, or no vectors or memory: the card is then
    /// better without.
    pub fn new(function: &Function, index: usize, most: usize) -> Option<Lanes> {
        let most = most.min(Spread::MOST).min(cpus().count());
        if most < 2 {
            return None;
        }
        let msix = MsiX::find(function)?;
        let count = most.min(usize::from(msix.entries()) - 1);
        if count < 2 {
            return None;
        }
        let (bar, offset) = msix.table_location();
        let Some(Bar::Memory { address, .. }) = function.bar(bar) else { return None };
        let table = <Arch as Devices>::map_device(address + offset, msix.table_len())?;
        let mut lanes = Lanes {
            index,
            sides: Vec::new_in(kmalloc()),
            waiting: Arc::try_new_in(AtomicU32::new(0), kmalloc()).ok()?,
            given: 0,
            vectors: [None; Spread::MOST + 1],
            reading: None,
            last: 0,
            budget: BUDGET,
        };
        lanes.sides.try_reserve_exact(count).ok()?;
        lanes.connect(function, count, &msix, &table)?;
        Some(lanes)
    }

    /// Makes `count` lanes, each with its thread and its vector, and gives
    /// the rest of the card a vector, which wakes the card's own thread. If
    /// there is not enough for all, what there is goes with the lanes.
    fn connect(
        &mut self,
        function: &Function,
        count: usize,
        msix: &MsiX,
        table: &Mmio,
    ) -> Option<()> {
        let source = function.address();
        let mut messages = [MsiMessage { address: 0, data: 0 }; Spread::MOST + 1];
        let (vector, message) =
            <Arch as Devices>::allocate_interrupt(source, super::on_interrupt, self.index)?;
        (self.vectors[0], messages[0]) = (Some(vector), message);
        for (number, cpu) in cpus().take(count).enumerate() {
            let place = self.index * Spread::MOST + number;
            let side = Side::new(number, self.waiting.clone());
            let side = Arc::try_new_in(side, kmalloc()).ok()?;
            self.sides.push_within_capacity(side.clone()).ok()?;
            let mut name = TextBuf::<16>::new();
            let _ = write!(name, "net{}-rx{number}", self.index);
            let options =
                Options::new().held().pinned(cpu).policy(Policy::Fair { nice: super::NICE });
            let thread = sched::spawn(name.as_str(), run, place, options).ok()?;
            let _ = side.thread.set(thread);
            *PLACES[place].lock_irq() = Some(side);
            let (vector, message) =
                <Arch as Devices>::allocate_interrupt_at(source, cpu, on_interrupt, place)?;
            (self.vectors[number + 1], messages[number + 1]) = (Some(vector), message);
        }
        msix.enable_masked(function);
        for (entry, message) in messages.into_iter().take(count + 1).enumerate() {
            msix.set_entry(table, entry as u16, message);
        }
        msix.unmask_all(function);
        Some(())
    }

    /// How the card is to spread its frames, by a key no one knows.
    pub fn spread(&self) -> Spread {
        let mut key = [0; 40];
        radix_random::fill(&mut key);
        Spread::new(self.sides.len(), key)
    }

    /// Takes the next lane's part from the card's driver: false if there is
    /// no memory for it.
    pub fn give(&mut self, lane: impl Lane + 'static) -> bool {
        let Some(side) = self.sides.get(self.given) else { return false };
        let Ok(lane) = Box::try_new_in(lane, kmalloc()) else { return false };
        *side.lane.lock() = Some(lane);
        self.given += 1;
        true
    }

    /// Starts the threads, which feed `interface`, the card's, from now on.
    pub fn start(&self, interface: &'static Interface) {
        for side in &self.sides {
            side.start(Some(interface));
        }
    }

    /// Takes the next packet, as `Link::receive_into` says: the lanes take
    /// turns, a batch each.
    pub fn receive(&mut self, into: &mut &'static mut [u8]) -> Option<Taken> {
        loop {
            if let Some((_, batch)) = &mut self.reading
                && let Some(taken) = batch.take(into)
            {
                return Some(taken);
            }
            if let Some((number, batch)) = self.reading.take()
                && let Some(side) = self.sides.get(number)
            {
                side.give_back(batch);
            }
            if self.budget == 0 {
                return None;
            }
            self.reading = Some(self.next()?);
            self.budget -= 1;
        }
    }

    /// The next batch, of the first lane after the last one that has any.
    fn next(&mut self) -> Option<(usize, BatchBox)> {
        let waiting = self.waiting.load(Ordering::Relaxed);
        let after = waiting & !(u32::MAX >> (31 - self.last));
        let number = if after != 0 { after } else { waiting }.trailing_zeros() as usize;
        let batch = self.sides.get(number)?.pop()?;
        self.last = number;
        Some((number, batch))
    }

    /// A poll is over: the next may read as much again.
    pub fn flush(&mut self) {
        self.budget = BUDGET;
    }

    /// Whether more is ready than the last poll read.
    pub fn waits(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) != 0
    }

    /// How many lanes there are.
    pub fn count(&self) -> usize {
        self.sides.len()
    }

    /// How many frames each took, and how many it dropped.
    pub fn counts(&self) -> impl Iterator<Item = (u64, u64)> {
        let count = |count: &AtomicU64| count.load(Ordering::Relaxed);
        self.sides.iter().map(move |side| (count(&side.frames), count(&side.dropped)))
    }

    /// How many received frames the lanes dropped.
    pub fn dropped(&self) -> u64 {
        self.sides.iter().map(|side| side.dropped.load(Ordering::Relaxed)).sum()
    }
}

/// Only the lanes of a card that could not be set up are dropped, after the
/// card.
impl Drop for Lanes {
    fn drop(&mut self) {
        for vector in self.vectors.iter_mut().filter_map(Option::take) {
            <Arch as Devices>::free_interrupt(vector);
        }
        for (number, side) in self.sides.iter().enumerate() {
            // Its thread finds that it has nothing to do.
            side.start(None);
            let place = PLACES[self.index * Spread::MOST + number].lock_irq().take();
            drop(place);
        }
    }
}

/// A lane's queue holds frames: wakes its thread.
fn on_interrupt(place: usize) {
    let Some(place) = PLACES.get(place) else { return };
    if let Some(side) = &*place.lock_irq()
        && let Some(thread) = side.thread.get()
    {
        sched::wake(thread);
    }
}

/// The thread of the lane at `place` in [`PLACES`].
fn run(place: usize) {
    let side = PLACES[place].lock_irq().clone();
    // It is gone already if the card could not be set up.
    let Some(side) = side else { return };
    let Some(&Some(interface)) = side.interface.get() else { return };
    let lane = side.lane.lock().take();
    let Some(mut lane) = lane else {
        error!("Net: {}: lane {} has no queue", interface.name, side.number);
        return;
    };
    let mut gather = Gather::new();
    let mut batches = 0;
    loop {
        // While the machine sleeps, the queue fills and its interrupt stays
        // off (ADR 1180).
        crate::sleep::devices::stay("net");
        let (frames, end) = round(&mut *lane, &mut gather, &mut batches);
        side.frames.fetch_add(frames, Ordering::Relaxed);
        side.dropped.store(lane.dropped(), Ordering::Relaxed);
        lane.flush();
        gather.finish();
        if side.exchange(&mut gather) {
            interface.poll_or_wake();
        }
        match end {
            End::Long => sched::yield_now(),
            // The queue's interrupt is on again.
            End::Empty => sched::block("net"),
            End::Starved => {
                if side.starve() {
                    sched::block_until(sched::now_ns().saturating_add(RETRY_NS), "net");
                }
            }
        }
    }
}

/// Takes frames from `lane` into `gather`, which has `batches` batches, and
/// is given more as it needs them: how many it took, and why it ended.
fn round(lane: &mut dyn Lane, gather: &mut Gather<BatchBox>, batches: &mut usize) -> (u64, End) {
    let mut frames = 0;
    while frames < ROUND {
        let Some(room) = gather.room(LONGEST) else {
            if *batches < BATCHES
                && let Some(batch) = new_batch()
                && gather.give(batch).is_ok()
            {
                *batches += 1;
                continue;
            }
            return (frames, End::Starved);
        };
        let Some(taken) = lane.take(room) else { return (frames, End::Empty) };
        gather.put(taken);
        frames += 1;
    }
    (frames, End::Long)
}

/// Why a round ended.
enum End {
    /// It was as long as it may be.
    Long,
    /// The queue had no more.
    Empty,
    /// There was nowhere to write a frame to.
    Starved,
}

/// A batch, in memory from the heap: `None` if there is none.
#[inline(never)]
fn new_batch() -> Option<BatchBox> {
    let batch = Box::try_new_uninit_in(kmalloc()).ok()?;
    Some(Box::write(batch, Batch::new(forever(LARGE)?)))
}
