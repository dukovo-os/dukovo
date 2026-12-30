// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Futexes (Phase 8, radix-address-space(2)): threads waiting on 32-bit
//! words of an address space, what a C library's locks and condition
//! variables sleep on.
//!
//! A word is named by a [`Key`]: in memory only its address space maps, by
//! the space and its address; in memory several spaces may map, each at
//! its own address (a shared mapping, a frame, a ring), by what they map
//! and the word's place in it, so that a wake in one process reaches the
//! waiters of another (`SpaceObject::futex_key`). Its waiters are kept in
//! one of [`BUCKETS`] lists, chosen by hashing the two, in the order they
//! came. `futex_wait` checks the word with the bucket locked,
//! so a `futex_wake` that comes after the word changed (it takes the same
//! lock) always finds the waiter: no wake-up is lost between the check and
//! the sleep. A word whose page is not there is not waited for with the
//! bucket locked: the page may be a file's, which its server gives when it
//! likes, and words of every other process are in the same bucket. The
//! call lets go of the bucket, makes the page and starts over
//! ([`make_ready`]). A woken waiter is taken off the list by its waker and told
//! so through its own flag, which is on its thread's scheduler side, on
//! the line the wake-up writes anyway, both with the list locked; the
//! waker wakes its thread once the list is unlocked, so that the thread,
//! which may run at once on the waker's CPU, does not find the list still
//! locked. The waiter's reference to its thread goes with the wake-up to
//! the queue the thread joins ([`sched::wake_given`]).
//!
//! Each list has a cache line of its own, which holds its lock and its
//! oldest waiter; the rest wait in a second list beside it, which the
//! first's lock covers too. A word one thread waits on, the usual case, is
//! then waited on and woken in that one line: the waker takes it from the
//! waiter's CPU once, with the lock.
//! One that stops waiting for another reason (a timeout, a signal) takes
//! itself off, unless a waker did first, which then counts as its
//! wake-up. A waiter without a deadline sleeps on its own, outside the
//! scheduler's wait table, as nothing but its waker, a signal or a stop
//! wakes it ([`sched::wake`]). The TLA+ model `kernel/radix/tla/Futex.tla`
//! checks that no wake-up is lost this way.
//!
//! A waiter on shared memory holds what it waits on until it is off its
//! list, so that its key names nothing else while it waits, even if every
//! space unmaps it.
//!
//! Since version 4 of the interface (ADR 0617) a waiter has a bit set, and
//! a wake passes over the waiters whose sets share no bit with its own
//! ([`wake`]); a requeue wakes some waiters of one word and moves others
//! to wait on another, where a wake of that word finds them, without
//! waking them ([`requeue`]); a wake-op changes one word in one atomic step
//! and wakes waiters of two ([`wake_op`]). The calls that work on two
//! words lock both lists, the one first in [`LISTS`] first, so that no two
//! of them wait for each other, and do all their work in one step: a
//! waiter that checked either word before cannot sleep through it. A
//! waiter's list is the one its thread's `futex_bucket` names, set when it
//! begins to wait and changed only by a requeue that holds both lists, so
//! a waiter that stops waiting for a timeout or a signal looks for itself
//! in the list it is in now ([`leave`]). A requeue moves a waiter only to
//! a word of the memory it waits in, which is what it holds; one whose
//! new word is in other memory is woken instead ([`move_waiters`]).

use alloc::vec::Vec;
use core::num::NonZeroU32;
use core::sync::atomic::Ordering;

use radix_abi::address_space::{FUTEX_ALL, FutexWaitFlags};
use radix_abi::errors::Kernel;
use radix_abi::process::ClockKind;
use radix_hal::{CpuLocal, Timer, UserMode};
use radix_linux::futex::WakeOp;
use radix_mm::Kmalloc;
use radix_sync::{Mutex, MutexGuard};

use super::anon::SharedRef;
use super::{FrameRef, RingRef, SharedFileRef, SpaceObject, kmalloc};
use crate::Arch;
use crate::sched::{self, ThinRef, ThreadRef, wait};
use crate::user::posix::signal::{self, Restart, interrupted};
use crate::user::{Result, UserRef, copy_from_user_now, error, fault_in};

/// How many lists waiters are spread over.
const BUCKETS: usize = 64;

/// How many waiters a wake takes off their list at a time, before it
/// wakes them with the list unlocked.
const WAKE_BATCH: usize = 8;

/// What names a word.
pub struct Key {
    /// What it is in, by address: its address space, or the memory spaces
    /// share.
    pub(super) owner: usize,
    /// Its address in the space, or its place in the shared memory.
    pub(super) offset: u64,
    /// The shared memory, which a waiter holds.
    pub(super) hold: Option<Held>,
}

impl Key {
    /// Whether `waiter` waits on the word this names.
    fn names(&self, waiter: &Waiter) -> bool {
        waiter.owner == self.owner && waiter.offset == self.offset
    }

    /// The place in [`LISTS`] of the list for the word this names.
    fn list(&self) -> usize {
        list(self.owner, self.offset)
    }
}

/// Memory several spaces may map, held by a waiter on a word of it: a
/// pointer each, so that a key stays small enough to move cheaply.
#[expect(dead_code, reason = "held only to keep the memory alive")]
pub enum Held {
    /// A shared mapping's pages.
    Pages(SharedRef),
    /// A frame.
    Frame(FrameRef),
    /// A ring's pages.
    Ring(RingRef),
    /// A file mapped shared.
    File(SharedFileRef),
}

/// A thread waiting on a word.
struct Waiter {
    owner: usize,
    offset: u64,
    /// Its bit set, never empty: a wake whose set shares no bit with it
    /// passes it over. Its niche keeps the oldest waiter, with the list's
    /// lock, in one line.
    bits: NonZeroU32,
    /// Whether its wait has an end ([`end_timed`]).
    timed: bool,
    /// Its thread, whose flag the waker sets, in one word.
    thread: ThinRef,
}

impl Waiter {
    /// Whether a wake of the word `key` names with the bit set `bits`
    /// wakes it.
    fn woken_by(&self, key: &Key, bits: u32) -> bool {
        key.names(self) && self.bits.get() & bits != 0
    }
}

/// One list of waiters, with its lock and its oldest waiter in one cache
/// line.
#[repr(align(64))]
struct List(Mutex<Waiters>);

const _: () = assert!(size_of::<List>() == 64, "a list's lock and oldest waiter share a line");

/// The waiters of one list, in the order they came: the oldest here, the
/// rest in the list's part of [`MORE`].
struct Waiters {
    first: Option<Waiter>,
    /// How many wait in [`MORE`]: none while `first` is empty.
    more: usize,
}

/// The lists of waiters.
static LISTS: [List; BUCKETS] =
    [const { List(Mutex::new(Waiters { first: None, more: 0 })) }; BUCKETS];

/// Each list's waiters after its oldest, made when first needed, and
/// locked only with that list locked.
static MORE: [Mutex<Option<Vec<Waiter, Kmalloc>>>; BUCKETS] = [const { Mutex::new(None) }; BUCKETS];

/// The list for the word a key names by `owner` and `offset`, by index.
fn list(owner: usize, offset: u64) -> usize {
    let hash = (owner as u64 ^ offset.rotate_left(17)).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    (hash >> 58) as usize % BUCKETS
}

impl Waiters {
    /// Adds `waiter` after the others of list `index`; gives it back if
    /// there is no memory for it.
    fn push(&mut self, index: usize, waiter: Waiter) -> core::result::Result<(), Waiter> {
        if self.first.is_none() {
            self.first = Some(waiter);
            return Ok(());
        }
        let mut more = MORE[index].lock();
        let rest = more.get_or_insert_with(|| Vec::new_in(kmalloc()));
        if rest.try_reserve(1).is_err() {
            return Err(waiter);
        }
        // Room was reserved above.
        let _ = rest.push_within_capacity(waiter);
        self.more += 1;
        Ok(())
    }

    /// Takes the oldest waiter of list `index` that `matches`, keeping the
    /// others in order.
    fn take(&mut self, index: usize, matches: impl Fn(&Waiter) -> bool) -> Option<Waiter> {
        if self.first.as_ref().is_some_and(&matches) {
            let taken = self.first.take();
            if self.more > 0 {
                self.more -= 1;
                self.first = MORE[index].lock().as_mut().map(|rest| rest.remove(0));
            }
            return taken;
        }
        if self.more == 0 {
            return None;
        }
        let mut more = MORE[index].lock();
        let rest = more.as_mut()?;
        let at = rest.iter().position(matches)?;
        self.more -= 1;
        Some(rest.remove(at))
    }

    /// Makes up to `count` of the waiters of list `index` on the word
    /// `from` names, oldest first, wait on the word at `offset` of the
    /// same memory instead, where they are: for a requeue whose two words
    /// share a list. Returns how many.
    fn rename(&mut self, index: usize, from: &Key, offset: u64, count: u32) -> u32 {
        let mut moved = 0;
        if let Some(first) = self.first.as_mut().filter(|w| count > 0 && from.names(w)) {
            first.offset = offset;
            moved += 1;
        }
        if self.more == 0 || moved == count {
            return moved;
        }
        let mut more = MORE[index].lock();
        let left = (count - moved) as usize;
        for waiter in more.iter_mut().flatten().filter(|w| from.names(w)).take(left) {
            waiter.offset = offset;
            moved += 1;
        }
        moved
    }
}

/// The lists of two words, locked: the one first in [`LISTS`] first, so
/// that two calls that each lock two lists cannot each hold one the other
/// waits for; one lock, and no second, when they share a list.
struct Pair {
    first: MutexGuard<'static, Waiters>,
    second: Option<MutexGuard<'static, Waiters>>,
    /// Whether the second word's list comes first in [`LISTS`].
    swapped: bool,
}

impl Pair {
    /// Locks the lists of the words `one` and `two` name.
    fn lock(one: &Key, two: &Key) -> Pair {
        let (a, b) = (one.list(), two.list());
        if a == b {
            return Pair { first: LISTS[a].0.lock(), second: None, swapped: false };
        }
        let (low, high) = (a.min(b), a.max(b));
        let first = LISTS[low].0.lock();
        // Lock order: the list first in LISTS, then the other.
        let second = Some(LISTS[high].0.lock_nested(1));
        Pair { first, second, swapped: b < a }
    }

    /// The first word's list and the second's: the same list twice is
    /// given as one, with `None` for the second.
    fn lists(&mut self) -> (&mut Waiters, Option<&mut Waiters>) {
        match (&mut self.second, self.swapped) {
            (None, _) => (&mut *self.first, None),
            (Some(second), false) => (&mut *self.first, Some(&mut **second)),
            (Some(second), true) => (&mut **second, Some(&mut *self.first)),
        }
    }
}

/// Threads taken off their lists as woken, to be woken once the lists
/// are unlocked: [`WAKE_BATCH`] of them at most.
struct Woken {
    threads: [Option<ThinRef>; WAKE_BATCH],
    count: usize,
}

impl Woken {
    fn new() -> Woken {
        Woken { threads: [const { None }; WAKE_BATCH], count: 0 }
    }

    /// Whether it holds as many threads as it can.
    fn is_full(&self) -> bool {
        self.count == WAKE_BATCH
    }

    /// Takes `waiter`, just taken off its list, as woken: its flag is set
    /// now, with the list locked, and its thread wakes in [`Woken::wake`].
    fn take(&mut self, waiter: Waiter) {
        debug_assert!(!self.is_full());
        waiter.thread.futex_woken.store(true, Ordering::Release);
        self.threads[self.count] = Some(waiter.thread);
        self.count += 1;
    }

    /// Wakes the threads it holds, giving each its waiter's reference
    /// ([`sched::wake_given`]), and holds none.
    fn wake(&mut self) {
        for thread in &mut self.threads[..self.count] {
            if let Some(thread) = thread.take() {
                sched::wake_given(thread.into_ref());
            }
        }
        self.count = 0;
    }
}

/// Takes the waiters on the word `key` names whose bit sets share a bit
/// with `bits` off `waiters`, its list, into `woken`, first come first,
/// until `count` are taken or `woken` is full; returns how many it took.
fn take(waiters: &mut Waiters, key: &Key, bits: u32, count: u32, woken: &mut Woken) -> u32 {
    let index = key.list();
    let mut taken = 0;
    while taken < count && !woken.is_full() {
        let Some(waiter) = waiters.take(index, |w| w.woken_by(key, bits)) else { break };
        woken.take(waiter);
        taken += 1;
    }
    taken
}

/// [`take`], until `count` are taken or none is left, for a call that
/// does its work in one step: each time `woken` fills, its threads wake
/// with the lists still locked.
fn take_all(waiters: &mut Waiters, key: &Key, bits: u32, count: u32, woken: &mut Woken) -> u32 {
    let mut taken = take(waiters, key, bits, count, woken);
    while taken < count && woken.is_full() {
        woken.wake();
        let more = take(waiters, key, bits, count - taken, woken);
        if more == 0 {
            break;
        }
        taken += more;
    }
    taken
}

/// What a waiter with a deadline waits on in the scheduler's table: its
/// own flag.
fn key_of(thread: &ThreadRef) -> usize {
    &raw const thread.futex_woken as usize
}

/// When a wait of radix-address-space(2)'s `futex_wait_set` with
/// `timeout_ns` and `flags` ends, on the kernel's clock: `None` for no
/// end. A time on the wall clock is made a time on the kernel's clock
/// once, as the wait begins: a change of the wall clock while it waits
/// does not move its end, as it does Linux's (ADR 0617). A time on the
/// monotonic clock is one as `user`'s process reads it, in its number
/// space (ADR 0956). A relative time is from now, or the end the call
/// kept if it runs again after a signal (`signal::relative_deadline`).
/// `realtime` without `absolute` is invalid_argument.
pub fn deadline(timeout_ns: u64, flags: FutexWaitFlags, user: &UserRef) -> Result<Option<u64>> {
    let absolute = flags.contains(FutexWaitFlags::ABSOLUTE);
    let realtime = flags.contains(FutexWaitFlags::REALTIME);
    if realtime && !absolute {
        return Err(Kernel::InvalidArgument.status(0));
    }
    if flags.contains(FutexWaitFlags::FOREVER) {
        return Ok(None);
    }
    Ok(Some(match (absolute, realtime) {
        (false, _) => signal::relative_deadline(user, timeout_ns),
        (true, false) => {
            user.process.clock_offsets().from_process(ClockKind::Monotonic, timeout_ns)
        }
        (true, true) => {
            let wall = <Arch as Timer>::wall_clock_ns().unwrap_or(0);
            sched::now_ns().saturating_add(timeout_ns.saturating_sub(wall))
        }
    }))
}

/// Whether a wait of `futex_wait_set` with `flags` waits for a time from
/// now: one whose end the call keeps if a signal interrupts it.
pub fn is_relative(flags: FutexWaitFlags) -> bool {
    !flags.contains(FutexWaitFlags::ABSOLUTE) && !flags.contains(FutexWaitFlags::FOREVER)
}

/// The word at `address` of the running thread's memory, read without
/// waiting for its page: `None` if the page is not there to be read.
fn word_now(address: u64) -> Option<u32> {
    let mut word = [0u8; 4];
    copy_from_user_now(&mut word, address).then(|| u32::from_le_bytes(word))
}

/// Makes the page of the word at `address` of the running thread's memory
/// ready to be read, or written if `write`, with no list locked, for a call
/// that found it not there and starts over: bad_address if it cannot be.
#[cold]
fn make_ready(address: u64, write: bool) -> Result<()> {
    let ready = radix_ipc::range::user_bytes(address, 4) && fault_in(address, 4, write);
    if ready { Ok(()) } else { Err(error(Kernel::BadAddress)) }
}

/// Waits while the word at `address` of `space`, the running thread's,
/// holds `expected`, until a wake whose bit set shares a bit with `bits`
/// (not 0), `deadline_ns` (on the kernel's clock) or a signal. `user` is
/// the running thread's program side.
pub fn wait(
    space: &SpaceObject,
    address: u64,
    expected: u32,
    bits: u32,
    deadline_ns: Option<u64>,
    user: &UserRef,
) -> Result<()> {
    let Some(bits) = NonZeroU32::new(bits).filter(|_| address.is_multiple_of(4)) else {
        return Err(Kernel::InvalidArgument.status(0));
    };
    // Borrowed: the waiter's reference is the one counted.
    let me = sched::running().ok_or(error(Kernel::Gone))?;
    // What the key holds stays held here until the waiter is off its list,
    // by its waker or by itself, both before this returns.
    let _held = loop {
        let Key { owner, offset, hold } = space.futex_key(address);
        let index = list(owner, offset);
        let mut waiters = LISTS[index].0.lock();
        // Read with the list locked: a waker changes the word before it
        // takes the lock.
        let Some(word) = word_now(address) else {
            drop(waiters);
            make_ready(address, false)?;
            continue;
        };
        if word != expected {
            return Err(error(Kernel::WouldBlock));
        }
        me.futex_woken.store(false, Ordering::Relaxed);
        // Read and changed only with the list it names locked.
        user.futex_bucket.store(index, Ordering::Relaxed);
        let timed = deadline_ns.is_some();
        let thread = ThinRef::new(ThreadRef::clone(&me));
        let waiter = Waiter { owner, offset, bits, timed, thread };
        if waiters.push(index, waiter).is_err() {
            return Err(error(Kernel::NoMemory));
        }
        break hold;
    };
    let done = || me.futex_woken.load(Ordering::Acquire) || sched::interrupted();
    let in_time = match deadline_ns {
        None => {
            // A wake that comes before the thread sleeps makes the sleep
            // return at once.
            while !done() {
                sched::block("futex");
            }
            true
        }
        Some(deadline) => wait::wait_until_or_timeout(key_of(&me), "futex", deadline, done),
    };
    if me.futex_woken.load(Ordering::Acquire) {
        return Ok(());
    }
    // Off its list, unless a waker took it off just now: then the
    // wake-up is this wait's. Its reference goes with the list unlocked.
    let Some(mine) = leave(user, &me) else { return Ok(()) };
    drop(mine);
    if !in_time {
        return Err(error(Kernel::TimedOut));
    }
    // As Linux's: a wait with a deadline runs again only if no handler
    // ran, so that a sleep a handler cuts short says so; one without runs
    // again unless the handler lacks SA_RESTART.
    let restart = if deadline_ns.is_some() { Restart::NoHandler } else { Restart::Always };
    Err(interrupted(restart))
}

/// Ends every wait that has an end, as a wake of its word would: the
/// machine slept, and the end stood still with the kernel's clock while the
/// time of day went on (ADR 1181). Who waits for a time of day works out
/// what is left of it and waits again, as after any wake-up that came too
/// early; the C library does.
pub fn end_timed() {
    for (index, list) in LISTS.iter().enumerate() {
        let mut batch = Woken::new();
        loop {
            let more = {
                let mut waiters = list.0.lock();
                while !batch.is_full()
                    && let Some(waiter) = waiters.take(index, |w| w.timed)
                {
                    batch.take(waiter);
                }
                batch.is_full()
            };
            batch.wake();
            if !more {
                break;
            }
        }
    }
}

/// Takes the running thread, `me`, whose program side is `user`, off the
/// list it waits in, unless a waker took it off first: then `None`. A
/// requeue may have moved it to another list since it began to wait; as
/// only a requeue that holds both lists changes `futex_bucket`, once the
/// list it names is locked, and it still names that list, the thread is
/// in that list or in none.
fn leave(user: &UserRef, me: &ThreadRef) -> Option<Waiter> {
    loop {
        let index = user.futex_bucket.load(Ordering::Relaxed);
        let mut waiters = LISTS[index].0.lock();
        if user.futex_bucket.load(Ordering::Relaxed) != index {
            continue;
        }
        return waiters.take(index, |w| core::ptr::eq(&raw const *w.thread, &raw const **me));
    }
}

/// Wakes up to `count` of the threads waiting on the word at `address` of
/// `space` whose bit sets share a bit with `bits` (not 0), first come
/// first woken; returns how many. The threads wake a batch at a time,
/// each once the list is unlocked.
pub fn wake(space: &SpaceObject, address: u64, count: u32, bits: u32) -> Result<u32> {
    if !address.is_multiple_of(4) || bits == 0 {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let key = space.futex_key(address);
    let list = &LISTS[key.list()].0;
    let mut woken = 0;
    let mut batch = Woken::new();
    loop {
        let more = {
            let mut waiters = list.lock();
            woken += take(&mut waiters, &key, bits, count - woken, &mut batch);
            batch.is_full() && woken < count
        };
        batch.wake();
        if !more {
            return Ok(woken);
        }
    }
}

/// Wakes up to `count` of the threads waiting on the word at `address` of
/// `space`, and moves up to `moved` of the others on it to wait on the
/// word at `to` instead, as radix-address-space(2)'s `futex_requeue`;
/// with `expected`, first checks that the word at `address` holds it
/// (would_block if not), which needs `space` to be the running thread's.
/// Returns how many it woke and how many it moved. The two may be the
/// same word: then the moved threads stay where they are, and are counted.
/// A thread that cannot be moved, for want of memory in the list of `to`
/// or as `to` is in other memory than it waits in ([`move_waiters`]), is
/// woken instead, which a waiter allows for as it allows for any early
/// wake-up, and counted as moved: the move cannot fail halfway.
pub fn requeue(
    space: &SpaceObject,
    address: u64,
    count: u32,
    to: u64,
    moved: u32,
    expected: Option<u32>,
) -> Result<(u32, u32)> {
    if !address.is_multiple_of(4) || !to.is_multiple_of(4) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let mut batch = Woken::new();
    let result = loop {
        let from = space.futex_key(address);
        let into = space.futex_key(to);
        let mut pair = Pair::lock(&from, &into);
        if let Some(expected) = expected {
            // Read with both lists locked: a waiter that saw another value
            // has been woken by whoever changed it, or will be.
            let Some(word) = word_now(address) else {
                drop(pair);
                make_ready(address, false)?;
                continue;
            };
            if word != expected {
                return Err(error(Kernel::WouldBlock));
            }
        }
        let (source, target) = pair.lists();
        let woken = take_all(source, &from, FUTEX_ALL, count, &mut batch);
        let moving = move_waiters(source, target, &from, &into, moved, &mut batch);
        break (woken, moving);
    };
    batch.wake();
    Ok(result)
}

/// The move of [`requeue`]: up to `count` waiters on the word `from`
/// names in `source` now wait on the word `into` names, in `target`, or in
/// `source` if that is its list too (`None`); returns how many.
///
/// A waiter holds, in its own frame, the memory of the word it began to
/// wait on (ADR 0798), and `owner` names that memory while it is held. So
/// a waiter moves only to a word of the same memory, which keeps its key
/// naming nothing else while it waits: with `into` in other memory, each
/// waiter is woken instead.
fn move_waiters(
    source: &mut Waiters,
    target: Option<&mut Waiters>,
    from: &Key,
    into: &Key,
    count: u32,
    woken: &mut Woken,
) -> u32 {
    if into.owner != from.owner {
        return take_all(source, from, FUTEX_ALL, count, woken);
    }
    let from_index = from.list();
    let Some(target) = target else {
        // One list: the waiters change their word where they are.
        return source.rename(from_index, from, into.offset, count);
    };
    let into_index = into.list();
    let mut moved = 0;
    while moved < count {
        let Some(mut waiter) = source.take(from_index, |w| from.names(w)) else { break };
        moved += 1;
        waiter.offset = into.offset;
        // Its list changes with both lists locked (`leave`). A futex
        // waiter is always a program's thread.
        if let Some(user) = waiter.thread.user() {
            user.futex_bucket.store(into_index, Ordering::Relaxed);
        }
        if let Err(waiter) = target.push(into_index, waiter) {
            // No memory to move it: it wakes instead.
            if woken.is_full() {
                woken.wake();
            }
            woken.take(waiter);
        }
    }
    moved
}

/// Changes the word at `to` of `space`, the running thread's, by
/// `operation` in one atomic step, wakes up to `count` of the threads
/// waiting on the word at `address`, and, if `operation`'s comparison
/// holds of the changed word's old value, up to `count_to` of those
/// waiting on `to`, as radix-address-space(2)'s `futex_wake_op`; returns
/// how many it woke in all. The change is made with both lists locked, so
/// that a waiter on either word that read it before cannot miss the wake.
pub fn wake_op(
    space: &SpaceObject,
    address: u64,
    count: u32,
    to: u64,
    count_to: u32,
    operation: WakeOp,
) -> Result<u32> {
    if !address.is_multiple_of(4) || !to.is_multiple_of(4) {
        return Err(Kernel::InvalidArgument.status(0));
    }
    let mut batch = Woken::new();
    let woken = loop {
        let first = space.futex_key(address);
        let second = space.futex_key(to);
        let mut pair = Pair::lock(&first, &second);
        let Some(old) = change_now(to, operation) else {
            drop(pair);
            make_ready(to, true)?;
            continue;
        };
        let (one, two) = pair.lists();
        let mut woken = take_all(one, &first, FUTEX_ALL, count, &mut batch);
        if operation.holds(old) {
            let list = match two {
                Some(two) => two,
                None => one,
            };
            woken += take_all(list, &second, FUTEX_ALL, count_to, &mut batch);
        }
        break woken;
    };
    batch.wake();
    Ok(woken)
}

/// Changes the word at `address` of the running thread's memory by
/// `operation`, in one atomic step, without waiting for its page; returns
/// its old value, or `None`, with nothing changed, if the page is not there
/// to be written.
fn change_now(address: u64, operation: WakeOp) -> Option<u32> {
    let mut old = word_now(address)?;
    loop {
        // With preemption off, a fault on the word ends the exchange
        // rather than making the page, as in `copy_from_user_now`.
        Arch::preempt_disable();
        let seen = Arch::user_compare_exchange(address, old, operation.apply(old));
        sched::preempt_enable();
        match seen {
            Some(seen) if seen == old => return Some(old),
            // Changed since it was read: again, from what it holds by then.
            seen => old = seen?,
        }
    }
}
