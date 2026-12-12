// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The numbers of one number space (ADR 0631), as Linux's PID namespaces
//! give them: each process and thread in the space, or in a space below
//! it, has a number there of its own, from 1 up, besides its machine
//! number, the kernel's, which is unique since boot.
//!
//! [`Numbers`] maps a space's numbers to machine numbers. A number is
//! given after the last one given, skipping those in use, and the count
//! starts again at 1 past [`NUMBER_LIMIT`], so that a number is used
//! again only long after it was let go, as Linux's are. Giving one never
//! takes memory: room is set aside first ([`Numbers::reserve`]), with
//! memory the caller found before it took its lock ([`Numbers::wants`]
//! and [`Numbers::adopt`]), so the kernel never allocates with a space's
//! lock held.
//!
//! A process group or session is named by its leader's number, and lives
//! as long as any member is in it, the leader or not. So a leader's number
//! is *held* ([`Numbers::hold`]) once the leader is reaped while its group
//! or session lives on, as Linux keeps a `struct pid` its group and
//! session still name: no other process is given it, `getpgid` reads it,
//! and `kill(-pgid)` reaches the group. It goes when the last member has
//! left ([`Numbers::let_go_unused`]), and a restored container claims it
//! again ([`Numbers::claim`]).
//!
//! The entries are kept in a vector in the order of their numbers, so
//! that a number is found by a binary search; a machine number is found
//! by a walk, which is as long as the space has threads.

use alloc::vec::Vec;
use core::alloc::Allocator;

/// The numbers of a space are below this: Linux's PID_MAX_LIMIT on 64-bit
/// machines, which systemd sets as `pid_max`.
pub const NUMBER_LIMIT: u32 = 4_194_304;

/// The deepest a space may be: the machine's is level 0 (Linux allows 32,
/// but no container nests past 3).
pub const LEVEL_MAX: u8 = 8;

/// The level of a space made below one at `parent`'s level, or `None`
/// past [`LEVEL_MAX`].
pub const fn level_below(parent: u8) -> Option<u8> {
    if parent < LEVEL_MAX { Some(parent + 1) } else { None }
}

/// One number in use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Its number in the space.
    pub number: u32,
    /// Whether it is a process's (its first thread's), not only a
    /// thread's.
    pub process: bool,
    /// Whether it names only a process group or session whose leader has
    /// been reaped ([`Numbers::hold`]); never a process's then.
    pub held: bool,
    /// The machine number it stands for.
    pub machine: u64,
}

/// Why a number could not be given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumbersError {
    /// No room was set aside for it.
    NotReserved,
    /// Every number below [`NUMBER_LIMIT`] is in use.
    Full,
    /// The machine number has a number here already.
    Exists,
    /// The number asked for is in use.
    InUse,
    /// The number asked for is 0 or past [`NUMBER_LIMIT`].
    OutOfRange,
}

/// The numbers of a space.
pub struct Numbers<A: Allocator> {
    /// The numbers in use, in their order.
    entries: Vec<Entry, A>,
    /// The entries room is set aside for and not yet given.
    reserved: usize,
    /// The number to try first.
    next: u32,
    /// How many of the entries are processes'.
    processes: u32,
}

impl<A: Allocator> Numbers<A> {
    /// No numbers, with entries kept in `storage`'s memory, which may be
    /// empty.
    pub fn new(mut storage: Vec<Entry, A>) -> Self {
        storage.clear();
        Numbers { entries: storage, reserved: 0, next: 1, processes: 0 }
    }

    /// How many entries the space would need room for to set aside one
    /// more, if it has not the room now: the caller finds memory for that
    /// many, without the lock, and gives it to [`Numbers::adopt`].
    pub fn wants(&self) -> Option<usize> {
        let need = self.entries.len() + self.reserved + 1;
        (need > self.entries.capacity()).then(|| need.max(self.entries.capacity() * 2).max(8))
    }

    /// Moves the entries into `storage` if it has room for them and more
    /// than they have now, and gives back the vector that has the less
    /// room, empty, for the caller to drop once its lock is let go.
    pub fn adopt(&mut self, mut storage: Vec<Entry, A>) -> Vec<Entry, A> {
        storage.clear();
        let need = self.entries.len() + self.reserved;
        if storage.capacity() <= self.entries.capacity() || storage.capacity() < need {
            return storage;
        }
        for &entry in &self.entries {
            // Room was checked above.
            let _ = storage.push_within_capacity(entry);
        }
        let mut old = core::mem::replace(&mut self.entries, storage);
        old.clear();
        old
    }

    /// Sets room aside for one number, if there is room: false if the
    /// caller must find more first ([`Numbers::wants`]).
    pub fn reserve(&mut self) -> bool {
        if self.wants().is_some() {
            return false;
        }
        self.reserved += 1;
        true
    }

    /// Gives back room [`Numbers::reserve`] set aside and no number took.
    pub fn unreserve(&mut self) {
        self.reserved = self.reserved.saturating_sub(1);
    }

    /// Gives `machine` a number, in room set aside for it, which this
    /// takes: the first not in use from the one after the last given,
    /// starting again at 1 past [`NUMBER_LIMIT`]. `process` says it is a
    /// process's.
    ///
    /// # Errors
    ///
    /// [`NumbersError::NotReserved`] if no room was set aside;
    /// [`NumbersError::Exists`] if `machine` has a number here already;
    /// [`NumbersError::Full`] if every number is in use.
    pub fn commit(&mut self, machine: u64, process: bool) -> Result<u32, NumbersError> {
        if self.reserved == 0 {
            return Err(NumbersError::NotReserved);
        }
        if self.entries.iter().any(|entry| entry.machine == machine) {
            return Err(NumbersError::Exists);
        }
        let (number, at) =
            self.free_from(self.next).or_else(|| self.free_from(1)).ok_or(NumbersError::Full)?;
        self.reserved -= 1;
        self.insert(at, Entry { number, process, held: false, machine });
        self.next = if number + 1 >= NUMBER_LIMIT { 1 } else { number + 1 };
        Ok(number)
    }

    /// Gives `machine` the number `number`, in room set aside for it,
    /// which this takes: for a process restored at the number it had
    /// (radix-process(2)'s `restore`), or with `held` a group's or
    /// session's whose leader had gone. A process claims a number held
    /// for its group or session in the held number's place, so that the
    /// number is never free between the two, and its members' group or
    /// session never without a number if the claim fails; the held
    /// number's machine number has a number here no more. The count of
    /// numbers to give next goes on as it was.
    ///
    /// # Errors
    ///
    /// As [`Numbers::commit`], and [`NumbersError::InUse`] if `number`
    /// is in use (a held number by anything but a process),
    /// [`NumbersError::OutOfRange`] if it is 0 or past [`NUMBER_LIMIT`].
    pub fn claim(
        &mut self,
        number: u32,
        machine: u64,
        process: bool,
        held: bool,
    ) -> Result<(), NumbersError> {
        if self.reserved == 0 {
            return Err(NumbersError::NotReserved);
        }
        if number == 0 || number >= NUMBER_LIMIT {
            return Err(NumbersError::OutOfRange);
        }
        if self.entries.iter().any(|entry| entry.machine == machine) {
            return Err(NumbersError::Exists);
        }
        let entry = Entry { number, process: process && !held, held, machine };
        match self.entries.binary_search_by_key(&number, |entry| entry.number) {
            Err(at) => {
                self.reserved -= 1;
                self.insert(at, entry);
            }
            Ok(at) if entry.process && self.entries[at].held => {
                self.reserved -= 1;
                self.entries[at] = entry;
                self.processes += 1;
            }
            Ok(_) => return Err(NumbersError::InUse),
        }
        Ok(())
    }

    /// Puts `entry` at `at`, in room set aside.
    fn insert(&mut self, at: usize, entry: Entry) {
        // Room was set aside.
        let _ = self.entries.push_within_capacity(entry);
        self.entries[at..].rotate_right(1);
        if entry.process {
            self.processes += 1;
        }
    }

    /// The first number not in use from `from` up, below
    /// [`NUMBER_LIMIT`], and where its entry goes.
    fn free_from(&self, from: u32) -> Option<(u32, usize)> {
        let mut at = self.entries.partition_point(|entry| entry.number < from);
        let mut number = from;
        while self.entries.get(at).is_some_and(|entry| entry.number == number) {
            number += 1;
            at += 1;
        }
        (number < NUMBER_LIMIT).then_some((number, at))
    }

    /// Lets `machine`'s number go, giving back whether it had one. A held
    /// number stays ([`Numbers::hold`]).
    pub fn release(&mut self, machine: u64) -> Option<u32> {
        let at = self.entries.iter().position(|entry| entry.machine == machine)?;
        if self.entries[at].held {
            return None;
        }
        let entry = self.entries.remove(at);
        if entry.process {
            self.processes -= 1;
        }
        Some(entry.number)
    }

    /// Keeps `machine`'s number, a reaped process's, for the process group
    /// or session it still names: it is no process's now, and stays until
    /// [`Numbers::let_go_unused`] finds nothing named by it. Returns
    /// whether it had one.
    pub fn hold(&mut self, machine: u64) -> bool {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.machine == machine) else {
            return false;
        };
        if entry.process {
            self.processes -= 1;
        }
        entry.process = false;
        entry.held = true;
        true
    }

    /// Lets go of each held number whose machine number `in_use` says no
    /// group or session is named by now. Takes no memory.
    pub fn let_go_unused(&mut self, mut in_use: impl FnMut(u64) -> bool) {
        self.entries.retain(|entry| !entry.held || in_use(entry.machine));
    }

    /// The held numbers' entries, in the order of their numbers.
    pub fn held(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|entry| entry.held)
    }

    /// The number of the thread or process whose machine number is
    /// `machine`, if it has one here.
    pub fn number(&self, machine: u64) -> Option<u32> {
        self.entries.iter().find(|entry| entry.machine == machine).map(|entry| entry.number)
    }

    /// The machine number of number `number`, if it is in use.
    pub fn machine(&self, number: u32) -> Option<u64> {
        let at = self.entries.binary_search_by_key(&number, |entry| entry.number).ok()?;
        Some(self.entries[at].machine)
    }

    /// The machine number of number `number` if it may name a process
    /// group or session: a process's, or one held for a group or session
    /// ([`Numbers::hold`]). A thread's names none, as a group is named by
    /// the process that made it.
    pub fn leader(&self, number: u32) -> Option<u64> {
        let at = self.entries.binary_search_by_key(&number, |entry| entry.number).ok()?;
        let entry = &self.entries[at];
        (entry.process || entry.held).then_some(entry.machine)
    }

    /// The processes' entries, in the order of their numbers.
    pub fn processes(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|entry| entry.process)
    }

    /// How many processes have numbers here.
    pub fn process_count(&self) -> u32 {
        self.processes
    }

    /// How many threads and processes have numbers here.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no number is in use.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Starts the count at `next`, as if the number before it had just
    /// been given: for the tests of the count's end.
    #[cfg(test)]
    pub(crate) fn set_next(&mut self, next: u32) {
        self.next = next;
    }
}
