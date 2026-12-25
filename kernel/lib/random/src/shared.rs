// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The generator every CPU shares, and when it is seeded.
//!
//! It is seeded at boot, and again when the machine turns out to be a
//! copy of the one it was: a virtual machine taken up from a snapshot has
//! the key it had when the snapshot was made, so two machines taken up
//! from one snapshot would give the same numbers. The host tells them
//! apart by a number of 16 bytes that it keeps in the machine's memory
//! and writes anew before a machine that was taken up runs (the VM
//! Generation ID). [`Shared::notice`] compares it with the last one seen
//! each time before numbers are made. That is a read of ordinary memory,
//! where an interrupt would come only after some numbers had been given
//! out.

use core::sync::atomic::{AtomicU8, AtomicU64, Ordering};

use radix_sync::{Once, SpinLock};

use crate::{Generator, Pool, Source, Sources, wipe};

/// How a machine that can be taken up from a snapshot more than once is
/// told from its copies ([`crate::watch`]).
#[derive(Clone, Copy)]
pub struct Watch {
    /// Reads the host's number for this run of the machine.
    pub read: fn() -> [u64; 2],
    /// Mixes what the CPU has at this moment into a pool: its random
    /// instructions and its clock.
    pub gather: fn(&mut Pool),
}

/// A generator for every CPU, with what decides when it is seeded.
pub(crate) struct Shared {
    generator: SpinLock<Generator>,
    /// The sources the last seed rested on, as [`Sources`] bits.
    sources: AtomicU8,
    /// How many times the generator has been seeded: a [`crate::Local`]
    /// generator takes a new key when this moves. Any program may have it
    /// seeded ([`Shared::mix`]), so it is too wide to come round to a
    /// number that a CPU has seen.
    generation: AtomicU64,
    watch: Once<Watch>,
    /// The number of the host's that the generator was last seeded with.
    /// It is written under the generator's lock, after `generation`: a CPU
    /// that finds the current number here sees the seeding it stands for.
    seen: [AtomicU64; 2],
}

impl Shared {
    /// A generator that has not been seeded and watches nothing.
    pub const fn new() -> Shared {
        Shared {
            generator: SpinLock::new(Generator::new()),
            sources: AtomicU8::new(0),
            generation: AtomicU64::new(0),
            watch: Once::new(),
            seen: [const { AtomicU64::new(0) }; 2],
        }
    }

    /// Seeds the generator with `pool`, mixed into the current key, and
    /// returns the sources that passed their health tests.
    pub fn seed(&self, pool: Pool) -> Sources {
        let (mut seed, sources) = pool.finish();
        self.reseed(&mut self.generator.lock(), &seed);
        wipe(&mut seed);
        self.sources.store(sources.0, Ordering::Relaxed);
        sources
    }

    /// Mixes what a program gave into the key. Nothing is known of it, so
    /// it counts as no source; it cannot make the numbers any easier to
    /// guess, because the new key is a hash that the old one is part of.
    pub fn mix(&self, bytes: &[u8]) {
        let mut pool = Pool::new();
        pool.mix(Source::Program, bytes);
        let (mut seed, _) = pool.finish();
        self.reseed(&mut self.generator.lock(), &seed);
        wipe(&mut seed);
    }

    /// Puts `seed` into `generator`, whose lock the caller holds, so that
    /// a CPU that sees the new generation takes its key from the new seed.
    fn reseed(&self, generator: &mut Generator, seed: &[u8; 32]) {
        generator.reseed(seed);
        self.generation.fetch_add(1, Ordering::Release);
    }

    /// Whether the generator has been seeded.
    pub fn is_seeded(&self) -> bool {
        self.generator.lock().is_seeded()
    }

    /// The sources the last seed rested on.
    pub fn sources(&self) -> Sources {
        Sources(self.sources.load(Ordering::Relaxed))
    }

    /// How many times the generator has been seeded.
    pub fn generation(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    /// Fills `out` with random bytes.
    pub fn fill(&self, out: &mut [u8]) {
        self.notice();
        self.generator.lock().fill(out);
    }

    /// 64 random bits.
    pub fn u64(&self) -> u64 {
        self.notice();
        self.generator.lock().next_u64()
    }

    /// Watches the host's number from here on, and seeds the generator
    /// with the one there is. False if a number is watched already: a
    /// machine has one.
    pub fn watch(&self, watch: Watch) -> bool {
        if self.watch.set(watch).is_err() {
            return false;
        }
        self.renew(&watch, (watch.read)());
        true
    }

    /// Seeds the generator anew if the machine has been taken up from a
    /// snapshot since it was last seeded. A machine that watches no number
    /// pays one branch.
    #[inline]
    pub fn notice(&self) {
        let Some(watch) = self.watch.get() else { return };
        let number = (watch.read)();
        if !self.has_seen(number) {
            self.renew(watch, number);
        }
    }

    /// Whether `number` is the one the generator was last seeded with.
    fn has_seen(&self, number: [u64; 2]) -> bool {
        self.seen[0].load(Ordering::Acquire) == number[0]
            && self.seen[1].load(Ordering::Acquire) == number[1]
    }

    /// Seeds the generator with `number` and what the CPU has at this
    /// moment. Several CPUs may get here at once: the first to take the
    /// lock seeds it, and the others find that done.
    #[cold]
    fn renew(&self, watch: &Watch, number: [u64; 2]) {
        let mut pool = Pool::new();
        for half in number {
            pool.mix_u64(Source::Generation, half);
        }
        (watch.gather)(&mut pool);
        let (mut seed, _) = pool.finish();
        let mut generator = self.generator.lock();
        // A machine whose number is all zeros has it seen before it is
        // watched. It is as good as one without a number.
        if !self.has_seen(number) {
            self.reseed(&mut generator, &seed);
            for (seen, half) in self.seen.iter().zip(number) {
                seen.store(half, Ordering::Release);
            }
        }
        drop(generator);
        wipe(&mut seed);
    }
}

#[cfg(test)]
mod tests {
    use core::cell::Cell;
    use std::sync::Barrier;

    use super::*;
    use crate::Local;

    std::thread_local! {
        /// The number each test's own thread has the host write.
        static NUMBER: Cell<[u64; 2]> = const { Cell::new([0; 2]) };
    }

    /// The number of this test's machine.
    fn number() -> [u64; 2] {
        NUMBER.get()
    }

    /// A machine with a seed the test knows, whose host has written
    /// `number`, and whose CPU has no randomness of its own.
    fn machine(number: [u64; 2]) -> Shared {
        NUMBER.set(number);
        let shared = Shared::new();
        let mut pool = Pool::new();
        pool.mix(Source::Jitter, b"the same at each boot");
        shared.seed(pool);
        assert!(shared.watch(Watch { read: self::number, gather: |_| {} }));
        shared
    }

    /// What two machines give that are taken up from one snapshot, the
    /// first with `first` for its number and the second with `second`.
    fn taken_up(first: [u64; 2], second: [u64; 2]) -> [(u64, u64); 2] {
        [first, second].map(|after| {
            // Machines made the same way hold the same keys, which is what
            // a snapshot gives each machine taken up from it.
            let shared = machine([1, 2]);
            let mut local = Local::new();
            local.fill_from(&shared, &mut [0; 8]);
            NUMBER.set(after);
            let mut own = [0; 8];
            local.fill_from(&shared, &mut own);
            (u64::from_le_bytes(own), shared.u64())
        })
    }

    #[test]
    fn two_machines_from_one_snapshot_give_different_numbers() {
        let [first, second] = taken_up([3, 4], [3, 5]);
        assert_ne!(first.0, second.0, "a CPU's own generator");
        assert_ne!(first.1, second.1, "the generator all share");
        let [first, second] = taken_up([3, 4], [6, 4]);
        assert_ne!(first.0, second.0, "the first half counts too");
        assert_ne!(first.1, second.1, "the first half counts too");
    }

    #[test]
    fn without_a_number_of_their_own_two_machines_give_the_same() {
        let [first, second] = taken_up([1, 2], [1, 2]);
        assert_eq!(first, second, "the test above would show nothing otherwise");
    }

    #[test]
    fn a_number_that_stays_seeds_nothing() {
        let shared = machine([7, 8]);
        let before = shared.generation();
        let mut local = Local::new();
        for _ in 0..100 {
            shared.u64();
            local.fill_from(&shared, &mut [0; 8]);
        }
        assert_eq!(shared.generation(), before);
    }

    #[test]
    fn a_changed_number_seeds_once_and_mixes_in_the_cpu() {
        std::thread_local! {
            static GATHERED: Cell<u32> = const { Cell::new(0) };
        }
        NUMBER.set([1, 1]);
        let shared = Shared::new();
        let gather = |pool: &mut Pool| {
            GATHERED.set(GATHERED.get() + 1);
            pool.mix_u64(Source::HardwareRandom, 9);
        };
        assert!(shared.watch(Watch { read: number, gather }));
        assert_eq!((shared.generation(), GATHERED.get()), (1, 1), "the first number seeds");
        NUMBER.set([1, 2]);
        shared.u64();
        shared.u64();
        shared.fill(&mut [0; 100]);
        assert_eq!((shared.generation(), GATHERED.get()), (2, 2));
    }

    #[test]
    fn a_machine_has_one_number() {
        let shared = machine([1, 2]);
        assert!(!shared.watch(Watch { read: || [9, 9], gather: |_| {} }));
        assert_eq!(shared.generation(), 2, "one seeding at boot and one for the first number");
    }

    #[test]
    fn cpus_that_notice_at_once_seed_once_and_all_follow() {
        /// The number of the machine this test's threads share.
        static HOST: [AtomicU64; 2] = [const { AtomicU64::new(1) }; 2];
        const CPUS: usize = 4;
        let shared = Shared::new();
        let read = || HOST.each_ref().map(|half| half.load(Ordering::Relaxed));
        assert!(shared.watch(Watch { read, gather: |_| {} }));
        for turn in 2..50 {
            HOST[1].store(turn, Ordering::Relaxed);
            let before = shared.generation();
            let start = Barrier::new(CPUS);
            std::thread::scope(|scope| {
                for _ in 0..CPUS {
                    scope.spawn(|| {
                        start.wait();
                        shared.notice();
                        assert_eq!(shared.generation(), before + 1, "seen before numbers are made");
                    });
                }
            });
            assert_eq!(shared.generation(), before + 1);
        }
    }

    #[test]
    fn what_a_program_gives_changes_the_numbers_but_counts_as_no_source() {
        let [with, without] = [true, false].map(|gives| {
            let shared = machine([1, 2]);
            let mut local = Local::new();
            local.fill_from(&shared, &mut [0; 8]);
            let mut pool = Pool::new();
            pool.passed(Source::Jitter);
            shared.seed(pool);
            if gives {
                shared.mix(b"a seed from outside");
            }
            assert!(shared.sources().contains(Source::Jitter));
            assert!(!shared.sources().contains(Source::Program));
            let mut own = [0; 8];
            local.fill_from(&shared, &mut own);
            own
        });
        assert_ne!(with, without);
    }
}
