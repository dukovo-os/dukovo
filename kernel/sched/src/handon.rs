// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether a thread that wakes another keeps it on its own CPU (ADR
//! 0831).
//!
//! A thread woken while another CPU sits idle goes to that CPU, which
//! runs it at once. That is right when its waker goes on working: the two
//! then run side by side. It is wrong when the waker has handed its work
//! on and waits for an answer, as a window's program does once it has
//! sent the desktop a frame, and the desktop once it has answered: the
//! idle CPU is interrupted and brought out of its sleep for a thread that
//! could have had the waker's CPU a few microseconds later, caches warm,
//! and the next wake-up brings it out again. Under a hypervisor each
//! such turn is an exit to the host and a virtual CPU woken; on a machine
//! of its own it is the way out of an idle state.
//!
//! Nothing tells the kernel which kind a waker is, so [`HandOn`] guesses
//! from what the waker did before, the way a processor guesses a branch:
//! for each thread that hands on, a small count of how often it waited
//! within [`GRACE_NS`] of doing so. A thread that mostly has keeps the
//! thread it wakes; if it then goes on after all, the kernel gives the
//! kept thread to the idle CPU when the grace is over, so a wrong guess
//! costs the woken thread that long and no more, and the count learns
//! from it.
//!
//! The kernel's side is `sched::maybe_handing_on` and what it leads to.
//! `/processes/stat` counts the threads kept (`kept`) and those given to
//! another CPU after all (`let_go`): many of the second beside the first
//! say that the guess is often wrong for what the machine runs. The boot
//! test `sched-hand-on` has two threads take turns, and one of them then
//! go on.

/// How long a thread has, once it has handed on, to wait for the guess
/// that it would to have been right, and how long a thread it kept stays
/// behind it before the kernel gives that thread to another CPU. The
/// threads of a frame wait within 10 to 20 µs of handing on on a desktop
/// processor, which leaves room for a slower one and for a hypervisor's
/// exits. A thread kept wrongly starts this much later than it would
/// have: of the order of what an idle CPU takes to leave a deep idle
/// state, or a virtual one to be woken by its host.
pub const GRACE_NS: u64 = 100_000;

/// How many threads' counts one CPU keeps: threads that share a count
/// share a guess.
pub const WAKERS: u32 = 32;

/// The bits of one count.
const BITS: u32 = u64::BITS / WAKERS;

/// The highest a count goes: from here two hand-ons in a row that went
/// on are needed before the thread keeps nothing again.
const SURE: u64 = (1 << BITS) - 1;

/// The count from which a thread is guessed to wait once it has handed
/// on.
const LIKELY: u64 = 2;

const _: () = assert!(WAKERS.is_power_of_two(), "the hash's top bits choose a count");
const _: () = assert!(BITS * WAKERS == u64::BITS, "the counts fill the word");
const _: () = assert!(LIKELY <= SURE, "a count reaches the guess");

/// One CPU's guess, for each thread that hands on there, of whether it
/// waits once it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HandOn(u64);

impl HandOn {
    /// A guess that has seen nothing: no thread keeps the thread it
    /// wakes until it has waited after handing on twice.
    pub const fn new() -> HandOn {
        HandOn(0)
    }

    /// The guess that [`HandOn::bits`] gave.
    pub const fn from_bits(bits: u64) -> HandOn {
        HandOn(bits)
    }

    /// The guess as a word, for where it is kept.
    pub const fn bits(self) -> u64 {
        self.0
    }

    /// Whether a thread that waited `after_ns` after it handed on waited
    /// soon enough to have been rightly guessed to.
    pub const fn in_time(after_ns: u64) -> bool {
        after_ns <= GRACE_NS
    }

    /// Whether the thread at address `waker` is guessed to wait once it
    /// has handed on: the thread it wakes then stays on its CPU.
    pub const fn keeps(self, waker: usize) -> bool {
        self.count(waker) >= LIKELY
    }

    /// MEASUREMENT ONLY: whether the thread's count is at its top.
    pub const fn sure(self, waker: usize) -> bool {
        self.count(waker) == SURE
    }

    /// Learns from a hand-on of the thread at address `waker`: it
    /// `waited` in time after it, or went on.
    pub fn record(&mut self, waker: usize, waited: bool) {
        let count = self.count(waker);
        let count = if waited { (count + 1).min(SURE) } else { count.saturating_sub(1) };
        let shift = HandOn::shift(waker);
        self.0 = (self.0 & !(SURE << shift)) | (count << shift);
    }

    /// The count of the thread at address `waker`.
    const fn count(self, waker: usize) -> u64 {
        (self.0 >> HandOn::shift(waker)) & SURE
    }

    /// Where in the word the count of the thread at address `waker` is:
    /// by the top bits of the address times the golden ratio's odd
    /// number, since threads' addresses differ in few bits, and not in
    /// the lowest.
    const fn shift(waker: usize) -> u32 {
        let hash = (waker as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
        (hash >> (u64::BITS - WAKERS.ilog2())) as u32 * BITS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two threads' addresses whose counts are apart.
    const DESKTOP: usize = 0xffff_8000_0123_4000;
    const PROGRAM: usize = 0xffff_8000_0456_7000;

    #[test]
    fn the_test_threads_counts_are_apart() {
        assert_ne!(HandOn::shift(DESKTOP), HandOn::shift(PROGRAM));
    }

    #[test]
    fn waiting_is_in_time_up_to_the_grace() {
        assert!(HandOn::in_time(0));
        assert!(HandOn::in_time(GRACE_NS));
        assert!(!HandOn::in_time(GRACE_NS + 1));
        assert!(!HandOn::in_time(u64::MAX));
    }

    #[test]
    fn a_new_guess_keeps_nothing() {
        let guess = HandOn::new();
        assert_eq!(guess, HandOn::default());
        assert!(!guess.keeps(DESKTOP));
        assert!(!guess.keeps(0));
        assert!(!guess.keeps(usize::MAX));
    }

    #[test]
    fn a_thread_keeps_from_its_third_hand_on_that_it_waits_after() {
        let mut guess = HandOn::new();
        let mut kept = [false; 4];
        for kept in &mut kept {
            *kept = guess.keeps(DESKTOP);
            guess.record(DESKTOP, true);
        }
        assert_eq!(kept, [false, false, true, true]);
    }

    #[test]
    fn a_thread_that_goes_on_never_keeps() {
        let mut guess = HandOn::new();
        for _ in 0..1000 {
            assert!(!guess.keeps(DESKTOP));
            guess.record(DESKTOP, false);
        }
        assert_eq!(guess, HandOn::new());
    }

    #[test]
    fn one_hand_on_that_went_on_does_not_unlearn_a_thread_that_waits() {
        let mut guess = HandOn::new();
        for _ in 0..8 {
            guess.record(DESKTOP, true);
        }
        guess.record(DESKTOP, false);
        assert!(guess.keeps(DESKTOP));
        // A second in a row does.
        guess.record(DESKTOP, false);
        assert!(!guess.keeps(DESKTOP));
    }

    #[test]
    fn a_change_of_ways_is_learnt_in_two_hand_ons() {
        let mut guess = HandOn::new();
        for _ in 0..64 {
            guess.record(DESKTOP, true);
        }
        let mut wrong = 0;
        for _ in 0..64 {
            wrong += u32::from(guess.keeps(DESKTOP));
            guess.record(DESKTOP, false);
        }
        assert_eq!(wrong, 2);
        for _ in 0..64 {
            wrong += u32::from(!guess.keeps(DESKTOP));
            guess.record(DESKTOP, true);
        }
        assert_eq!(wrong, 4);
    }

    #[test]
    fn threads_with_counts_apart_are_guessed_apart() {
        let mut guess = HandOn::new();
        for _ in 0..4 {
            guess.record(DESKTOP, true);
            guess.record(PROGRAM, false);
        }
        assert!(guess.keeps(DESKTOP));
        assert!(!guess.keeps(PROGRAM));
        for _ in 0..4 {
            guess.record(PROGRAM, true);
        }
        assert!(guess.keeps(DESKTOP));
        assert!(guess.keeps(PROGRAM));
    }

    #[test]
    fn the_word_round_trips() {
        let mut guess = HandOn::new();
        guess.record(DESKTOP, true);
        guess.record(PROGRAM, true);
        guess.record(PROGRAM, true);
        let again = HandOn::from_bits(guess.bits());
        assert_eq!(again, guess);
        assert!(again.keeps(PROGRAM));
        assert!(!again.keeps(DESKTOP));
    }

    #[test]
    fn every_address_has_a_count_in_range() {
        let mut guess = HandOn::new();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut seen = 0u32;
        for _ in 0..100_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let waker = (seed & !0x3f) as usize;
            let shift = HandOn::shift(waker);
            assert!(shift < u64::BITS && shift.is_multiple_of(BITS));
            seen |= 1 << (shift / BITS);
            let before = guess;
            guess.record(waker, seed & (1 << 40) != 0);
            // Only that thread's count moved, by one at the most.
            let moved = before.bits() ^ guess.bits();
            assert_eq!(moved & !(SURE << shift), 0);
            assert!(guess.count(waker).abs_diff(before.count(waker)) <= 1);
        }
        assert_eq!(seen, u32::MAX, "the addresses spread over every count");
    }
}
