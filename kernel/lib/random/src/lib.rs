// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The Radix kernel's random number generator.
//!
//! One ChaCha20 generator with fast key erasure ([`Generator`]) serves the
//! whole kernel: KASLR, and from Phase 5 the `getrandom` capability that
//! every process receives. The architecture layer seeds it at the very
//! start of boot, before KASLR picks the kernel's address: it gathers
//! input from every entropy source the machine has (on x86-64, RDSEED,
//! RDRAND and the timing jitter of the time-stamp counter) into a
//! [`Pool`], which hashes all of it with BLAKE2s, and hands the pool to
//! [`seed`]. Because every source goes through the hash, the seed is
//! unpredictable as long as any one source is, so no single source has to
//! be trusted: not the CPU's generator, which cannot be audited, and not
//! the jitter, which is hard to measure.
//!
//! The [`health`] tests decide which sources the boot log says the seed
//! rests on; they never keep a source out of the pool.
//!
//! Requests from programs go to a generator per CPU ([`Local`]), keyed
//! from the kernel's generator and keyed again whenever that one is
//! seeded, so that CPUs asking at once never wait for each other.
//!
//! A virtual machine that is taken up from a snapshot has the keys it had
//! then, and so has every other machine taken up from it. [`watch`] keeps
//! them apart (ADR 1253).
//!
//! The lock around the generator does not mask interrupts, so interrupt
//! handlers must not use it (`docs/design/random.md`).

#![cfg_attr(not(test), no_std)]
#![forbid(unsafe_code)]

mod blake2s;
mod chacha;
mod generator;
pub mod health;
mod shared;

pub use blake2s::{Blake2s, hash};
pub use generator::{BATCH, Batch, CHUNK, Generator};
use shared::Shared;
pub use shared::Watch;

/// The kernel's generator.
static KERNEL: Shared = Shared::new();

/// A kind of entropy source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Source {
    /// The CPU's entropy source read directly (x86-64 RDSEED).
    HardwareSeed = 1,
    /// The CPU's own deterministic generator (x86-64 RDRAND).
    HardwareRandom = 2,
    /// Variation in how long the same work takes, read from a cycle
    /// counter.
    Jitter = 4,
    /// The host's number for one run of a virtual machine ([`Watch`]). It
    /// tells machines apart and is no secret.
    Generation = 8,
    /// The clock when a machine was taken up.
    Clock = 16,
    /// Bytes a program wrote to `/devices/random` or `/devices/urandom`.
    Program = 32,
}

/// A set of [`Source`]s.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sources(u8);

impl Sources {
    /// No sources.
    pub const NONE: Sources = Sources(0);

    /// Whether `source` is in the set.
    pub fn contains(self, source: Source) -> bool {
        self.0 & source as u8 != 0
    }

    /// Adds `source` to the set.
    pub fn insert(&mut self, source: Source) {
        self.0 |= source as u8;
    }

    /// Whether the set is empty.
    pub fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Input gathered for a seed. Everything mixed in is hashed with BLAKE2s,
/// each input tagged with its source and length.
#[derive(Default)]
pub struct Pool {
    hash: Blake2s,
    passed: Sources,
}

impl Pool {
    /// An empty pool.
    pub const fn new() -> Pool {
        Pool { hash: Blake2s::new(), passed: Sources::NONE }
    }

    /// Mixes `bytes` from `source` into the pool.
    pub fn mix(&mut self, source: Source, bytes: &[u8]) {
        self.hash.update(&[source as u8]);
        self.hash.update(&(bytes.len() as u32).to_le_bytes());
        self.hash.update(bytes);
    }

    /// Mixes one 64-bit value from `source` into the pool.
    pub fn mix_u64(&mut self, source: Source, value: u64) {
        self.mix(source, &value.to_le_bytes());
    }

    /// Records that `source` passed its health test.
    pub fn passed(&mut self, source: Source) {
        self.passed.insert(source);
    }

    /// The sources that passed their health tests.
    pub fn sources(&self) -> Sources {
        self.passed
    }

    /// The seed: a hash of everything mixed in.
    fn finish(self) -> ([u8; 32], Sources) {
        let passed = self.passed;
        let mut hash = self.hash;
        hash.update(b"radix-random pool v1");
        (hash.finalize(), passed)
    }
}

/// Seeds the kernel's generator with `pool`, mixing it into the current
/// key, and returns the sources that passed their health tests.
pub fn seed(pool: Pool) -> Sources {
    KERNEL.seed(pool)
}

/// Mixes `bytes` that a program gave into the kernel's generator, and by
/// that into every CPU's. They cannot make its numbers any easier to
/// guess, and count as no source.
pub fn mix(bytes: &[u8]) {
    KERNEL.mix(bytes);
}

/// Seeds the kernel's generator, and by that every CPU's, whenever the
/// machine has been taken up from a snapshot: the number `watch` reads is
/// compared with the last one before any numbers are made. False if one
/// is watched already.
pub fn watch(watch: Watch) -> bool {
    KERNEL.watch(watch)
}

/// Whether the kernel's generator has been seeded.
pub fn is_seeded() -> bool {
    KERNEL.is_seeded()
}

/// The sources the last seed rested on.
pub fn sources() -> Sources {
    KERNEL.sources()
}

/// Fills `out` with random bytes from the kernel's generator.
pub fn fill(out: &mut [u8]) {
    KERNEL.fill(out);
}

/// 64 random bits from the kernel's generator.
pub fn u64() -> u64 {
    KERNEL.u64()
}

/// A generator for one CPU, for the requests of programs: its key comes
/// from the kernel's generator, and it takes a new one, mixed into the
/// old, whenever the kernel's generator is seeded again. Its output is as
/// unpredictable as the kernel's, and fast key erasure makes it forward
/// secret the same way; it makes its key stream a [`Batch`] at a time.
pub struct Local {
    batch: Batch,
    /// The seeding of the kernel's generator that its key came from.
    generation: Option<u64>,
}

impl Local {
    /// A generator that takes its key on first use.
    pub const fn new() -> Local {
        Local { batch: Batch::new(), generation: None }
    }

    /// Fills `out` with random bytes.
    pub fn fill(&mut self, out: &mut [u8]) {
        self.fill_from(&KERNEL, out);
    }

    /// [`Local::fill`], with keys from `shared`.
    fn fill_from(&mut self, shared: &Shared, out: &mut [u8]) {
        self.follow_reseeds(shared);
        self.batch.fill(out);
    }

    /// `N` random words, of at most [`BATCH`] bytes together.
    pub fn words<const N: usize>(&mut self) -> [u64; N] {
        self.follow_reseeds(&KERNEL);
        self.batch.words()
    }

    /// 64 random bits.
    pub fn u64(&mut self) -> u64 {
        let [word] = self.words();
        word
    }

    /// Takes a new key if `shared` has been seeded since the last one, or
    /// has to be seeded first; the batch then throws away what the old key
    /// made.
    fn follow_reseeds(&mut self, shared: &Shared) {
        shared.notice();
        let generation = shared.generation();
        if self.generation != Some(generation) {
            let mut key = [0u8; 32];
            shared.fill(&mut key);
            self.batch.reseed(&key);
            wipe(&mut key);
            self.generation = Some(generation);
        }
    }
}

impl Default for Local {
    fn default() -> Local {
        Local::new()
    }
}

/// A random number below `bound`, each equally likely; 0 if `bound` is 0.
pub fn below(bound: u64) -> u64 {
    below_from(bound, u64)
}

/// A number below `bound` from the random 64-bit numbers `next` gives,
/// each equally likely; 0 if `bound` is 0. For a caller with a generator
/// of its own, such as a CPU's [`Local`], which makes its numbers a batch
/// at a time where the kernel's generator makes a block for each.
pub fn below_from(bound: u64, mut next: impl FnMut() -> u64) -> u64 {
    if bound == 0 {
        return 0;
    }
    // Numbers below 2^64 mod bound would make the low results more likely;
    // what is left is a whole number of runs of `bound`.
    let threshold = bound.wrapping_neg() % bound;
    loop {
        let x = next();
        if x >= threshold {
            return x % bound;
        }
    }
}

/// Overwrites a secret with zeros. The read through `black_box` keeps the
/// compiler from dropping the stores as dead.
pub(crate) fn wipe<T: Copy + Default>(secret: &mut [T]) {
    secret.fill(T::default());
    core::hint::black_box(&*secret);
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Bytes as lowercase hexadecimal.
    pub fn hex(bytes: &[u8]) -> String {
        use core::fmt::Write;
        let mut text = String::new();
        for b in bytes {
            let _ = write!(text, "{b:02x}");
        }
        text
    }

    /// A key given as bytes, as ChaCha20's words.
    pub fn key_words(bytes: &[u8; 32]) -> [u32; 8] {
        core::array::from_fn(|i| {
            u32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]])
        })
    }

    #[test]
    fn pools_depend_on_source_and_content() {
        let seed_of = |inputs: &[(Source, &[u8])]| {
            let mut pool = Pool::new();
            for &(source, bytes) in inputs {
                pool.mix(source, bytes);
            }
            pool.finish().0
        };
        let a = seed_of(&[(Source::Jitter, b"abc")]);
        assert_eq!(a, seed_of(&[(Source::Jitter, b"abc")]));
        assert_ne!(a, seed_of(&[(Source::HardwareSeed, b"abc")]));
        assert_ne!(a, seed_of(&[(Source::Jitter, b"abd")]));
        // Lengths are hashed, so inputs cannot be regrouped.
        assert_ne!(
            seed_of(&[(Source::Jitter, b"ab"), (Source::Jitter, b"c")]),
            seed_of(&[(Source::Jitter, b"a"), (Source::Jitter, b"bc")])
        );
    }

    #[test]
    fn the_kernel_generator_is_seeded_and_serves_requests() {
        let mut pool = Pool::new();
        pool.mix_u64(Source::Jitter, 0x1234);
        pool.passed(Source::Jitter);
        let sources = seed(pool);
        assert!(sources.contains(Source::Jitter));
        assert!(!sources.contains(Source::HardwareRandom));
        assert!(is_seeded());
        let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
        fill(&mut a);
        fill(&mut b);
        assert_ne!(a, b);
        assert_ne!(u64(), u64());
    }

    #[test]
    fn local_generators_differ_and_follow_reseeds() {
        let mut pool = Pool::new();
        pool.mix_u64(Source::Jitter, 0x5678);
        seed(pool);
        let (mut a, mut b) = (Local::new(), Local::new());
        let (x, y) = (a.u64(), b.u64());
        assert_ne!(x, y);
        assert_ne!(a.u64(), x);
        let before = a.generation;
        let mut pool = Pool::new();
        pool.mix_u64(Source::Jitter, 0x9abc);
        seed(pool);
        a.u64();
        // Other tests may seed it too, so only "newer" is certain.
        assert!(a.generation > before);
    }

    #[test]
    fn below_stays_below_and_reaches_every_value() {
        assert_eq!(below(0), 0);
        assert_eq!(below(1), 0);
        let mut seen = [false; 7];
        for _ in 0..1000 {
            let x = below(7);
            assert!(x < 7);
            seen[x as usize] = true;
        }
        assert!(seen.iter().all(|&s| s));
        assert!(below(u64::MAX) < u64::MAX);
        assert!(below(1 << 63) < 1 << 63);
    }

    #[test]
    fn below_from_skips_numbers_that_would_favour_the_low_results() {
        // Below 2^64 mod 3 = 1, the one number 0 would make 0 more likely.
        let mut numbers = [0, 0, 5].into_iter();
        assert_eq!(below_from(3, || numbers.next().unwrap()), 5 % 3);
        let mut counter = 0u64;
        for _ in 0..100 {
            let x = below_from(1000, || {
                counter = counter.wrapping_add(0x9e37_79b9_7f4a_7c15);
                counter
            });
            assert!(x < 1000);
        }
        assert_eq!(below_from(0, || unreachable!("no number is needed")), 0);
    }
}
