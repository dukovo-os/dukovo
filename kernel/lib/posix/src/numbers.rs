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
        let entry = Entry { number, process, machine };
        // Room was set aside.
        let _ = self.entries.push_within_capacity(entry);
        self.entries[at..].rotate_right(1);
        self.next = if number + 1 >= NUMBER_LIMIT { 1 } else { number + 1 };
        if process {
            self.processes += 1;
        }
        Ok(number)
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

    /// Lets `machine`'s number go, giving back whether it had one.
    pub fn release(&mut self, machine: u64) -> Option<u32> {
        let at = self.entries.iter().position(|entry| entry.machine == machine)?;
        let entry = self.entries.remove(at);
        if entry.process {
            self.processes -= 1;
        }
        Some(entry.number)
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
