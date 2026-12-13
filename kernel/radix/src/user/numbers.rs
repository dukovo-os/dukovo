// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Number spaces (Phase 18, radix-number-space(2), ADR 0631): the numbers
//! the processes and threads in a space have there, as Linux's PID
//! namespaces give them.
//!
//! Every process and thread keeps its machine number, the scheduler's,
//! unique since boot, which the native methods take and give. A process
//! in a space also has a number there, from 1 up, and one in each space
//! above it up to the machine's, which has no map: its numbers are the
//! machine numbers. A [`NumberSpace`] maps its numbers to machine numbers
//! with `radix_posix::numbers::Numbers`.
//!
//! A process is given its numbers when it joins a space before it runs
//! ([`join`]), or when `fork` makes it in its parent's; each thread it
//! starts after its first is given numbers too, and lets them go when it
//! ends; a process lets go of its own once nothing holds it, so a zombie
//! keeps its numbers until it is waited for, as on Linux. The first
//! process to join a space is its process 1, which `posix` treats as
//! Linux treats a namespace's init: the space's orphans go to it, it is
//! spared the signals it has no handler for, and its end kills the rest
//! of the space and closes it to new processes ([`NumberSpace::end`]).
//!
//! A reaped process group or session leader's numbers are held while a
//! member of its group or session lives on (`posix` holds and lets them
//! go with the process tree locked), so that `getpgid` and `kill(-pgid)`
//! go on naming the group.
//!
//! A space may have clocks of its own (ADR 0956): CLOCK_MONOTONIC and
//! CLOCK_BOOTTIME a fixed distance from the machine's, as Linux's time
//! namespaces have them, set before its first process joins
//! ([`NumberSpace::set_clock_offsets`]) and copied into a space made below
//! it. The kernel's readings and deadlines for its processes go through
//! `radix_posix::clocks`, and the vDSO reads the offsets from a page of
//! the space's own (`super::vdso::offsets_page`).
//!
//! Locking: a space's map is locked alone, after the process tree's lock
//! or a process's state lock if one is held, and nothing is locked or
//! allocated under it but its clock offsets page's lock, which is taken
//! alone otherwise. The room a number takes is found first, with no
//! lock held ([`NumberSpace::set_aside`]), so that a number is given under
//! any lock: a process keeps its space with its threads, under its state's
//! lock, which `join` holds as it gives the process its numbers.

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};

use radix_abi::errors::{File, Kernel};
use radix_abi::number_space::{
    self as abi, ClockOffsetsResults, InfoResults, ListArgs, ListResults, LocalArgs, LocalResults,
    MachineArgs, MachineResults, NumberPair, SetClockOffsetsArgs,
};
use radix_cap::{ObjectKind, Rights, SlotRef};
use radix_hal::UserMode;
use radix_klog::info;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_posix::clocks::ClockOffsets;
use radix_posix::numbers::{self as rules, LEVEL_MAX, Numbers, NumbersError};
use radix_sync::SpinLock;

use super::memory::FrameRef;
use super::methods::{Answer, answer};
use super::objects::{self, Object};
use super::process::ProcessObject;
use super::{Result, UserRef, error, vdso};
use crate::Arch;

/// A number space, shared. Its allocator is a reference, so that a
/// process keeps its space in 16 bytes: the process object is built on the
/// stack (ADR 0058).
pub type NumbersRef = Arc<NumberSpace, &'static Kmalloc>;

/// The heap spaces are made on.
static SPACES: Kmalloc = HEAP.with(Flags::MAY_SLEEP);

/// A number space.
pub struct NumberSpace {
    /// Its level: 1 for one made below the machine's.
    level: u8,
    /// The space it was made below, `None` for one below the machine's.
    parent: Option<NumbersRef>,
    /// Its numbers.
    ids: SpinLock<Numbers<Kmalloc>>,
    /// Its process 1's machine number, 0 until one has joined.
    first: AtomicU64,
    /// Set once its process 1 has ended: no process joins it again.
    ended: AtomicBool,
    /// How many processes have numbers in it, as its map last counted.
    count: AtomicU32,
    /// Its id, which a Linux program's `/proc/<n>/ns/pid` shows.
    id: u64,
    /// How far its CLOCK_MONOTONIC and CLOCK_BOOTTIME are from the
    /// machine's. Set only with its map locked and empty: a process that
    /// takes a number here after reads them with no lock.
    monotonic_ns: AtomicI64,
    boottime_ns: AtomicI64,
    /// The clock offsets page its processes' spaces map, `None` while it
    /// has no offsets.
    clock_page: SpinLock<Option<FrameRef>>,
}

fn kmalloc() -> Kmalloc {
    HEAP.with(Flags::MAY_SLEEP)
}

/// Makes a space below `parent`, or below the machine's for `None`, with
/// `parent`'s clock offsets, as Linux copies a time namespace's offsets
/// into one made below it.
///
/// # Errors
///
/// invalid_argument if `parent` is LEVEL_MAX deep; no_memory.
pub fn make(parent: Option<&NumbersRef>) -> Result<NumbersRef> {
    let level = rules::level_below(parent.map_or(0, |parent| parent.level))
        .ok_or(error(Kernel::InvalidArgument))?;
    let offsets = parent.map_or(ClockOffsets::NONE, |parent| parent.clock_offsets());
    let space = NumberSpace {
        level,
        parent: parent.cloned(),
        ids: SpinLock::new(Numbers::new(Vec::new_in(kmalloc()))),
        first: AtomicU64::new(0),
        ended: AtomicBool::new(false),
        count: AtomicU32::new(0),
        id: super::memberships::next_id(),
        monotonic_ns: AtomicI64::new(offsets.monotonic_ns),
        boottime_ns: AtomicI64::new(offsets.boottime_ns),
        clock_page: SpinLock::new(parent.and_then(|parent| parent.clock_page())),
    };
    Arc::try_new_in(space, &SPACES).map_err(|_| error(Kernel::NoMemory))
}

impl NumberSpace {
    /// Its id, which a Linux program's `/proc/self/ns/pid` shows.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Its process 1's machine number, 0 until one has joined.
    pub fn first(&self) -> u64 {
        self.first.load(Ordering::Acquire)
    }

    /// Whether its process 1 has ended.
    pub fn has_ended(&self) -> bool {
        self.ended.load(Ordering::Acquire)
    }

    /// How far its clocks are from the machine's.
    pub fn clock_offsets(&self) -> ClockOffsets {
        ClockOffsets {
            monotonic_ns: self.monotonic_ns.load(Ordering::Relaxed),
            boottime_ns: self.boottime_ns.load(Ordering::Relaxed),
        }
    }

    /// The clock offsets page of its own, `None` while it has no offsets.
    pub fn clock_page(&self) -> Option<FrameRef> {
        self.clock_page.lock().clone()
    }

    /// Sets how far its clocks are from the machine's (radix-number-space(2)'s
    /// `set_clock_offsets`), with a clock offsets page of its own for them.
    ///
    /// # Errors
    ///
    /// busy once a process has had a number here, as Linux refuses a time
    /// namespace's offsets once a process has entered it; no_memory if
    /// there is no memory for the page.
    pub fn set_clock_offsets(&self, offsets: ClockOffsets) -> Result<()> {
        let page = vdso::offsets_page(offsets)?;
        let old = {
            let ids = self.ids.lock();
            if !ids.is_empty() || self.first() != 0 {
                return Err(error(Kernel::Busy));
            }
            self.monotonic_ns.store(offsets.monotonic_ns, Ordering::Relaxed);
            self.boottime_ns.store(offsets.boottime_ns, Ordering::Relaxed);
            core::mem::replace(&mut *self.clock_page.lock(), page)
        };
        // An old page goes with the locks let go: no space maps it, as no
        // process was here to map it.
        drop(old);
        Ok(())
    }

    /// Sets room aside for one number, finding memory for it with no lock
    /// held.
    fn reserve(&self) -> Result<()> {
        loop {
            let wants = {
                let mut ids = self.ids.lock();
                if ids.reserve() {
                    return Ok(());
                }
                ids.wants()
            };
            let Some(wants) = wants else { continue };
            let mut storage = Vec::new_in(kmalloc());
            storage.try_reserve_exact(wants).map_err(|_| error(Kernel::NoMemory))?;
            let old = self.ids.lock().adopt(storage);
            // Let go of with the lock let go.
            drop(old);
        }
    }

    /// Whether it is `outer` or below it: any space is, if `outer` is the
    /// machine's (`None`).
    pub fn within(&self, outer: Option<&NumbersRef>) -> bool {
        outer.is_none_or(|outer| self.is_within(outer))
    }

    /// Whether it is `outer` or below it.
    fn is_within(&self, outer: &NumberSpace) -> bool {
        let mut at = Some(self);
        while let Some(space) = at {
            if core::ptr::eq(space, outer) {
                return true;
            }
            at = space.parent.as_deref();
        }
        false
    }

    /// Gives `machine`, a process's (`process`) or a thread's machine
    /// number, a number here and in each space above, up to the machine's,
    /// and returns its number here. A process given its numbers in a space
    /// no process has joined yet is the space's process 1.
    ///
    /// # Errors
    ///
    /// no_memory if there is no memory for the numbers, if any of the
    /// spaces has every number in use, or if any has ended, as Linux's
    /// `fork` fails with ENOMEM in a namespace whose init has ended.
    pub fn give(&self, machine: u64, process: bool) -> Result<u32> {
        self.set_aside(None)?.take(machine, process)?.ok_or(error(Kernel::NoMemory))
    }

    /// Sets room aside for a number here and in each space above, but in
    /// those `from` shares, `from` and those above it, where a process in
    /// `from` has its numbers already: memory is found first, with no
    /// lock held, so that the numbers can then be given under any lock.
    ///
    /// # Errors
    ///
    /// no_memory if there is no memory for the room.
    pub fn set_aside(&self, from: Option<&NumberSpace>) -> Result<Room<'_>> {
        let mut room = Room { levels: [None; LEVEL_MAX as usize], count: 0 };
        let mut at = Some(self);
        while let Some(space) = at
            && !from.is_some_and(|from| from.is_within(space))
        {
            // On a failure, `room` lets go of what it holds.
            space.reserve()?;
            room.levels[room.count] = Some(space);
            room.count += 1;
            at = space.parent.as_deref();
        }
        Ok(room)
    }

    /// Puts a process, numbered `machine`, that has its numbers in space
    /// `from` in this space instead, in `room` set aside for it here
    /// ([`NumberSpace::set_aside`]): it is given numbers in the spaces of
    /// this one's that `from` does not share, and lets go of those it has
    /// in the spaces of `from`'s that this one does not. Returns its number
    /// here. Takes the spaces' locks alone, so its caller may hold another.
    ///
    /// # Errors
    ///
    /// As [`NumberSpace::give`], and then it keeps the numbers it had.
    pub fn take_from(
        &self,
        room: Room<'_>,
        machine: u64,
        from: Option<&NumberSpace>,
    ) -> Result<u32> {
        let given = room.take(machine, true)?;
        let Some(number) = given.or_else(|| self.local(machine)) else {
            self.release_apart(machine, from);
            return Err(error(Kernel::NoMemory));
        };
        if let Some(from) = from {
            from.release_apart(machine, Some(self));
        }
        Ok(number)
    }

    /// [`NumberSpace::take_from`], at `number` here: a process restored at
    /// the number it had. Returns that number.
    ///
    /// # Errors
    ///
    /// As [`Room::claim`], and then it keeps the numbers it had; occupied
    /// if it is in a space below this one, where it has another number
    /// here already.
    pub fn claim_from(
        &self,
        room: Room<'_>,
        number: u32,
        machine: u64,
        from: Option<&NumberSpace>,
    ) -> Result<u32> {
        // `room` has no room here when `from` is this space or below it:
        // the process has its number here, which must be `number`, or it
        // would be told one that may be another process's.
        if from.is_some_and(|from| from.is_within(self)) {
            if self.local(machine) != Some(number) {
                return Err(error(Kernel::Occupied));
            }
        } else {
            room.claim(number, machine, true, false)?;
        }
        if let Some(from) = from {
            from.release_apart(machine, Some(self));
        }
        Ok(number)
    }

    /// Lets go of the numbers `machine` has here and in each space above
    /// that `kept` does not share: `kept` and those above it keep theirs.
    fn release_apart(&self, machine: u64, kept: Option<&NumberSpace>) {
        let mut at = Some(self);
        while let Some(space) = at
            && !kept.is_some_and(|kept| kept.is_within(space))
        {
            space.forget(machine);
            at = space.parent.as_deref();
        }
    }

    /// Lets `machine`'s number here go.
    fn forget(&self, machine: u64) {
        let mut ids = self.ids.lock();
        if ids.release(machine).is_some() {
            self.count.store(ids.process_count(), Ordering::Release);
        }
    }

    /// Lets go of the numbers `machine` has here and in each space above.
    /// A held number stays ([`NumberSpace::hold`]).
    pub fn release(&self, machine: u64) {
        self.release_apart(machine, None);
    }

    /// Keeps the numbers `machine`, a reaped process, has here and in each
    /// space above, for the process group or session it still names
    /// (`radix_posix::numbers::Numbers::hold`).
    pub fn hold(&self, machine: u64) {
        for space in self.chain() {
            let mut ids = space.ids.lock();
            if ids.hold(machine) {
                space.count.store(ids.process_count(), Ordering::Release);
            }
        }
    }

    /// Lets go of the held numbers here and in each space above that
    /// `named` says no process group or session names now. `named` runs
    /// under each space's lock, so it takes no lock and allocates nothing.
    pub fn let_go_unnamed(&self, named: &dyn Fn(u64) -> bool) {
        for space in self.chain() {
            space.ids.lock().let_go_unused(named);
        }
    }

    /// The machine number held for number `number` here: a process
    /// group's or session's whose leader has gone, or is still to be
    /// restored.
    pub fn held(&self, number: u32) -> Option<u64> {
        self.ids.lock().held().find(|entry| entry.number == number).map(|entry| entry.machine)
    }

    /// Lets go of `machine`'s held numbers here and in each space above,
    /// as the leader restored at that number takes it.
    pub fn let_go_held(&self, machine: u64) {
        self.let_go_unnamed(&|held| held != machine);
    }

    /// The space it was made below, `None` for one below the machine's.
    pub fn parent(&self) -> Option<&NumbersRef> {
        self.parent.as_ref()
    }

    /// It and the spaces above it, nearest first.
    fn chain(&self) -> impl Iterator<Item = &NumberSpace> {
        core::iter::successors(Some(self), |space| space.parent.as_deref())
    }

    /// The number here of the thread or process whose machine number is
    /// `machine`, if it is in this space or below it.
    pub fn local(&self, machine: u64) -> Option<u32> {
        self.ids.lock().number(machine)
    }

    /// The machine number of number `number` here, if one has it.
    pub fn machine(&self, number: u64) -> Option<u64> {
        self.ids.lock().machine(u32::try_from(number).ok()?)
    }

    /// The machine number of number `number` here if it may name a process
    /// group or session: a process's, or one held for a group or session.
    pub fn leader(&self, number: u32) -> Option<u64> {
        self.ids.lock().leader(number)
    }

    /// Closes the space to new processes, as its process 1 has ended:
    /// whether this was the end that closed it.
    pub fn end(&self) -> bool {
        !self.ended.swap(true, Ordering::AcqRel)
    }
}

/// Room set aside for one number in each of a chain of spaces, the
/// first the lowest ([`NumberSpace::set_aside`]): taken by
/// [`Room::take`], or given back when dropped.
pub struct Room<'a> {
    levels: [Option<&'a NumberSpace>; LEVEL_MAX as usize],
    count: usize,
}

impl Room<'_> {
    /// Gives `machine`, a process's (`process`) or a thread's machine
    /// number, its numbers in the room's spaces, one lock at a time, and
    /// returns its number in the first if there is one. A process given
    /// its numbers in a space no process has joined yet is the space's
    /// process 1.
    ///
    /// # Errors
    ///
    /// no_memory if any of the spaces has every number in use, or has
    /// ended; then it is given none.
    pub fn take(mut self, machine: u64, process: bool) -> Result<Option<u32>> {
        let levels = core::mem::replace(&mut self.levels, [None; LEVEL_MAX as usize]);
        let count = core::mem::take(&mut self.count);
        let mut number = None;
        let mut given = 0;
        for (index, space) in levels[..count].iter().flatten().enumerate() {
            let mut ids = space.ids.lock();
            if given < index || space.has_ended() {
                ids.unreserve();
                continue;
            }
            match ids.commit(machine, process) {
                Ok(here) => {
                    given += 1;
                    if index == 0 {
                        number = Some(here);
                    }
                    space.count.store(ids.process_count(), Ordering::Release);
                }
                Err(_) => ids.unreserve(),
            }
        }
        if given < count {
            for space in levels[..given].iter().flatten() {
                space.forget(machine);
            }
            return Err(error(Kernel::NoMemory));
        }
        if process
            && number.is_some()
            && let Some(first) = levels[0]
        {
            let _ = first.first.compare_exchange(0, machine, Ordering::AcqRel, Ordering::Acquire);
        }
        Ok(number)
    }
}

impl Room<'_> {
    /// Gives `machine` the number `number` in the room's first space, and
    /// numbers in the spaces above as [`Room::take`] does: a process's
    /// (`process`) restored at the number it had, or with `held` the number
    /// of a process group or session whose leader is gone, kept as a
    /// reaped leader's is ([`NumberSpace::hold`]). A process given number
    /// 1 in a space no process has joined yet is its process 1.
    ///
    /// # Errors
    ///
    /// occupied if `number` is in use in the first space; invalid_argument
    /// if it is 0 or past NUMBER_LIMIT; no_memory as [`Room::take`]. Then
    /// it is given none.
    pub fn claim(mut self, number: u32, machine: u64, process: bool, held: bool) -> Result<()> {
        let levels = core::mem::replace(&mut self.levels, [None; LEVEL_MAX as usize]);
        let count = core::mem::take(&mut self.count);
        let mut failed = None;
        let mut given = 0;
        for (index, space) in levels[..count].iter().flatten().enumerate() {
            let mut ids = space.ids.lock();
            if failed.is_some() || space.has_ended() {
                ids.unreserve();
                failed.get_or_insert(error(Kernel::NoMemory));
                continue;
            }
            let claimed = if index == 0 {
                ids.claim(number, machine, process, held).map_err(|why| match why {
                    NumbersError::InUse => error(Kernel::Occupied),
                    NumbersError::OutOfRange => error(Kernel::InvalidArgument),
                    NumbersError::NotReserved | NumbersError::Full | NumbersError::Exists => {
                        error(Kernel::NoMemory)
                    }
                })
            } else {
                // Above, a held number is held as a reaped leader's is.
                ids.commit(machine, process)
                    .map(|_| {
                        if held {
                            ids.hold(machine);
                        }
                    })
                    .map_err(|_| error(Kernel::NoMemory))
            };
            match claimed {
                Ok(()) => {
                    given += 1;
                    space.count.store(ids.process_count(), Ordering::Release);
                }
                Err(why) => {
                    ids.unreserve();
                    failed = Some(why);
                }
            }
        }
        if let Some(why) = failed {
            for space in levels[..given].iter().flatten() {
                space.forget(machine);
            }
            return Err(why);
        }
        if process
            && !held
            && number == 1
            && let Some(first) = levels[0]
        {
            let _ = first.first.compare_exchange(0, machine, Ordering::AcqRel, Ordering::Acquire);
        }
        Ok(())
    }
}

impl Drop for Room<'_> {
    fn drop(&mut self) {
        for space in self.levels[..self.count].iter().flatten() {
            space.ids.lock().unreserve();
        }
    }
}

/// Whether `inner`, a process's space (`None` for the machine's), is
/// `outer` or below it.
pub fn within(inner: Option<&NumbersRef>, outer: &NumbersRef) -> bool {
    inner.is_some_and(|inner| inner.is_within(outer))
}

/// `machine`, a thread's or process's machine number, as `viewer` sees
/// it: the same in the machine's space, its number in `viewer`'s space
/// otherwise, and `None` if it is not in that space or below it. 0 is
/// none, and stays 0.
pub fn seen_by(viewer: &ProcessObject, machine: u64) -> Option<u64> {
    if machine == 0 || !viewer.in_space() {
        return Some(machine);
    }
    viewer.numbers()?.local(machine).map(u64::from)
}

/// The machine number of the thread or process that `viewer` sees as
/// `number`: the same in the machine's space, `None` if its space has no
/// such number. 0 is none, and stays 0.
pub fn named_by(viewer: &ProcessObject, number: u64) -> Option<u64> {
    if number == 0 || !viewer.in_space() {
        return Some(number);
    }
    viewer.numbers()?.machine(number)
}

/// radix-process(2)'s `make_number_space`: a space below `user`'s
/// process's own, whose capability, with every right, goes in its slot
/// `to`.
pub fn make_in(user: &UserRef, to: u32) -> Result<()> {
    let parent = user.process.numbers();
    let space = make(parent.as_ref())?;
    let (level, id) = (space.level, space.id);
    let kind = ObjectKind::NumberSpace;
    let mut object = Some(Object::NumberSpace(space));
    objects::create(SlotRef::new(user.cspace, to), kind, kind.rights(), &mut object, None)?;
    info!("Numbers: process {} made number space {id} at level {level}", user.process.number());
    Ok(())
}

/// The space the capability in `user`'s slot `slot` names, if it has
/// `needs`.
pub fn space_at(user: &UserRef, slot: u32, needs: Rights) -> Result<NumbersRef> {
    let (_, Object::NumberSpace(space)) =
        objects::lookup(user.cspace, slot, ObjectKind::NumberSpace, needs)?
    else {
        return Err(error(Kernel::Gone));
    };
    Ok(space)
}

/// Puts `process`, which has not run, in `space`, giving it its numbers
/// there: the number-space half of radix-process(2)'s `join`, for a
/// process its caller made. `space` must be the caller's (`maker`'s) own
/// or below it.
///
/// # Errors
///
/// invalid_argument if `process` has run or is in a space already, or if
/// `space` is not `maker`'s or below it; no_memory as
/// [`NumberSpace::give`] fails.
pub fn join(maker: &ProcessObject, process: &ProcessObject, space: &NumbersRef) -> Result<()> {
    if maker.in_space() && !within(Some(space), &maker.numbers().ok_or(error(Kernel::Gone))?) {
        return Err(error(Kernel::InvalidArgument));
    }
    process.join_numbers(space)
}

/// Writes `pairs` into the user's buffer at `address`, `len` bytes long,
/// as many as fit, and returns how many there are.
fn write_pairs(address: u64, len: u64, space: &NumberSpace) -> Result<u32> {
    let room = usize::try_from(len).unwrap_or(usize::MAX) / NumberPair::SIZE;
    // Copied out of the map first: nothing is copied to the user with its
    // lock held. On the stack, a page at a time.
    const BATCH: usize = 64;
    let mut done = 0;
    let mut count;
    loop {
        let mut batch = [(0u32, 0u64); BATCH];
        let mut taken = 0;
        {
            let ids = space.ids.lock();
            count = ids.process_count();
            for entry in ids.processes().skip(done).take(BATCH.min(room.saturating_sub(done))) {
                batch[taken] = (entry.number, entry.machine);
                taken += 1;
            }
        }
        for (index, &(number, machine)) in batch[..taken].iter().enumerate() {
            let at = address + ((done + index) * NumberPair::SIZE) as u64;
            let mut bytes = [0u8; NumberPair::SIZE];
            bytes[NumberPair::OFFSET_NUMBER..NumberPair::OFFSET_NUMBER + 4]
                .copy_from_slice(&number.to_le_bytes());
            bytes[NumberPair::OFFSET_MACHINE..NumberPair::OFFSET_MACHINE + 8]
                .copy_from_slice(&machine.to_le_bytes());
            if !radix_ipc::range::user_bytes(at, bytes.len() as u64)
                || !Arch::copy_to_user(at, &bytes)
            {
                return Err(error(Kernel::BadAddress));
            }
        }
        done += taken;
        if taken < BATCH {
            break;
        }
    }
    Ok(count)
}

/// The number_space interface, on the capability in `user`'s slot `slot`.
#[inline(never)]
pub fn method(user: &UserRef, slot: u32, label: u32, args: &[u64; 8]) -> Result<Answer> {
    let needs = match label {
        abi::SET_CLOCK_OFFSETS => Rights::WRITE,
        abi::CLOCK_OFFSETS => Rights::NONE,
        _ => Rights::READ,
    };
    let space = space_at(user, slot, needs)?;
    match label {
        abi::INFO => {
            abi::InfoArgs::decode(args)?;
            let results = InfoResults {
                level: u32::from(space.level),
                first: space.first(),
                count: space.count.load(Ordering::Acquire),
                id: space.id,
            };
            answer(label, InfoResults::WORDS, results.encode())
        }
        abi::LOCAL => {
            let a = LocalArgs::decode(args)?;
            let number = space.local(a.machine).ok_or(File::NotFound.status(0))?;
            let results = LocalResults { number: u64::from(number) };
            answer(label, LocalResults::WORDS, results.encode())
        }
        abi::MACHINE => {
            let a = MachineArgs::decode(args)?;
            let machine = space.machine(a.number).ok_or(File::NotFound.status(0))?;
            answer(label, MachineResults::WORDS, MachineResults { machine }.encode())
        }
        abi::LIST => {
            let a = ListArgs::decode(args)?;
            let count = write_pairs(a.buffer.address, a.buffer.len, &space)?;
            answer(label, ListResults::WORDS, ListResults { count }.encode())
        }
        abi::SET_CLOCK_OFFSETS => {
            let a = SetClockOffsetsArgs::decode(args)?;
            let offsets = ClockOffsets { monotonic_ns: a.monotonic_ns, boottime_ns: a.boottime_ns };
            space.set_clock_offsets(offsets)?;
            info!(
                "Numbers: number space {} reads CLOCK_MONOTONIC {} ns and CLOCK_BOOTTIME {} ns \
                 from the machine's",
                space.id, offsets.monotonic_ns, offsets.boottime_ns
            );
            answer(label, 0, [0; 8])
        }
        abi::CLOCK_OFFSETS => {
            abi::ClockOffsetsArgs::decode(args)?;
            let offsets = space.clock_offsets();
            let results = ClockOffsetsResults {
                monotonic_ns: offsets.monotonic_ns,
                boottime_ns: offsets.boottime_ns,
            };
            answer(label, ClockOffsetsResults::WORDS, results.encode())
        }
        _ => Err(error(Kernel::NoSuchMethod)),
    }
}

// The rules' limits are the interface's.
const _: () = assert!(LEVEL_MAX as u32 == abi::LEVEL_MAX);
const _: () = assert!(rules::NUMBER_LIMIT == abi::NUMBER_LIMIT);
