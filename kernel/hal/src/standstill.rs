// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! How the CPUs of a sleeping machine agree that the kernel's clock may
//! stop, and which of them starts it again (ADR 1181).
//!
//! The kernel's clock does not count the time a machine sleeps, so that no
//! timeout of a program or of the kernel runs out over a night, and no
//! periodic work of the kernel wakes the machine. It can stand only while
//! nothing reads it: while every CPU rests in its idle loop. That is
//! reached in *rounds*:
//!
//! - The thread that puts the machine to sleep *asks* for a round, and
//!   blocks. The CPU it asked on leads the round.
//! - Each other CPU, with nothing left to run, *joins* from its idle loop
//!   and rests. One that has something due before the round's time to
//!   gather is up does not join, and an interrupt takes a CPU that has
//!   joined out again.
//! - Once all others have joined, the leader makes the clock *stand* and
//!   rests too. If they have not when the time is up, it gives the round
//!   up, and nothing was late: no CPU that joined had anything due.
//! - The first CPU an interrupt reaches *starts* the clock, before the
//!   interrupt's handler runs, and interrupts the others, which arm their
//!   timers again. A CPU that wakes meanwhile waits until the clock runs.
//!
//! The thread that asked then runs again, and asks for another round
//! unless the interrupt brought a reason to wake up.
//!
//! All of it is one word, changed by compare-and-swap: the round's number,
//! its phase, how many CPUs have joined, and how often one did. The number
//! keeps a CPU that is late to leave one round from being counted out of
//! the next. The leader notes the counter's value, then makes the clock
//! stand; a CPU that ran in between, and may have read the clock, has
//! changed the word at least by how often one joined.
//! `Standstill.tla` in `kernel/hal/tla` checks that the clock stands only
//! while every CPU rests, that a CPU has its timer armed again before
//! anything runs on it, and that every round ends once an interrupt comes.

use core::hint;
use core::sync::atomic::{AtomicU64, Ordering};

/// Where a round is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum Phase {
    /// No round is under way: the clock runs.
    Runs,
    /// CPUs join; the clock runs.
    Gathers,
    /// Every CPU rests, and the clock stands.
    Stands,
    /// A CPU has woken and starts the clock.
    Starts,
}

/// The word, taken apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Word {
    round: u32,
    /// How often a CPU joined, in [`JOINS_BITS`] bits.
    joins: u16,
    phase: Phase,
    joined: u16,
}

/// How many bits count how often a CPU joined. A leader would have to be
/// held up, interrupts masked, for 16,384 joins between two instructions
/// to take one word for another.
const JOINS_BITS: u32 = 14;
const JOINS_MASK: u16 = (1 << JOINS_BITS) - 1;

impl Word {
    fn unpack(word: u64) -> Word {
        let phase = match (word >> 16) & 3 {
            0 => Phase::Runs,
            1 => Phase::Gathers,
            2 => Phase::Stands,
            _ => Phase::Starts,
        };
        let joins = (word >> 18) as u16 & JOINS_MASK;
        Word { round: (word >> 32) as u32, joins, phase, joined: word as u16 }
    }

    fn pack(self) -> u64 {
        u64::from(self.round) << 32
            | u64::from(self.joins & JOINS_MASK) << 18
            | (self.phase as u64) << 16
            | u64::from(self.joined)
    }
}

/// What a CPU that leaves a round has to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    /// Arm its timer again, and no more: the clock runs.
    ClockRuns,
    /// Start the clock, then call [`Rounds::started`]: it stands until
    /// then, and every other CPU waits for it.
    StartsClock,
}

/// The rounds of a machine: one at a time.
pub struct Rounds(AtomicU64);

impl Default for Rounds {
    fn default() -> Rounds {
        Rounds::new()
    }
}

impl Rounds {
    /// No round is under way.
    pub const fn new() -> Rounds {
        Rounds(AtomicU64::new(0))
    }

    fn load(&self) -> Word {
        Word::unpack(self.0.load(Ordering::SeqCst))
    }

    /// Changes the word from `from` to `to`, unless it is another by now.
    fn change(&self, from: Word, to: Word) -> bool {
        let (from, to) = (from.pack(), to.pack());
        self.0.compare_exchange(from, to, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }

    /// Puts the round `round` in `phase`, with nobody joined: for the one
    /// thread or CPU that may.
    fn set(&self, round: u32, phase: Phase) {
        self.0.store(Word { round, joins: 0, phase, joined: 0 }.pack(), Ordering::SeqCst);
    }

    /// Begins a round, and returns its number, never 0. For one thread
    /// alone, which has seen the round before end ([`Rounds::is_over`]).
    pub fn ask(&self) -> u32 {
        let round = self.load().round.wrapping_add(1).max(1);
        self.set(round, Phase::Gathers);
        round
    }

    /// The round that gathers, if one does: with what the thread that
    /// asked for it wrote before.
    pub fn gathers(&self) -> Option<u32> {
        let word = Word::unpack(self.0.load(Ordering::Acquire));
        (word.phase == Phase::Gathers).then_some(word.round)
    }

    /// The calling CPU joins the round `round`: returns how many have, it
    /// among them, or `None` if the round no longer gathers.
    pub fn join(&self, round: u32) -> Option<u16> {
        loop {
            let word = self.load();
            if word.round != round || word.phase != Phase::Gathers {
                return None;
            }
            let joined = word.joined + 1;
            let joins = word.joins.wrapping_add(1);
            if self.change(word, Word { joins, joined, ..word }) {
                return Some(joined);
            }
        }
    }

    /// The leader joins the round `round` as the last, if all `others`
    /// have: `note` notes the counter's value, at which the clock then
    /// stands. Returns whether it does; if not, a CPU woke, and what was
    /// noted counts for nothing. Once it stands any CPU may start it
    /// again, from what was noted.
    pub fn stand(&self, round: u32, others: u16, note: impl FnOnce()) -> bool {
        let word = self.load();
        if word.round != round || word.phase != Phase::Gathers || word.joined != others {
            return false;
        }
        note();
        self.change(word, Word { phase: Phase::Stands, ..word })
    }

    /// Ends the round `round` if it gathers, and waits for a CPU that
    /// starts the clock: the clock runs when this returns. Returns whether
    /// it ended it, so that the caller interrupts the CPUs that joined. Not
    /// for a CPU that has joined.
    pub fn give_up(&self, round: u32) -> bool {
        loop {
            let word = self.load();
            if word.round != round || word.phase == Phase::Runs {
                return false;
            }
            if word.phase == Phase::Gathers
                && self.change(word, Word { phase: Phase::Runs, joined: 0, ..word })
            {
                return true;
            }
            hint::spin_loop();
        }
    }

    /// The calling CPU, which joined the round `round` or stopped its
    /// clock, wakes: it leaves the round. Returns with the clock running,
    /// unless it is the caller that starts it.
    pub fn leave(&self, round: u32) -> Left {
        loop {
            let word = self.load();
            if word.round != round {
                return Left::ClockRuns;
            }
            match word.phase {
                Phase::Runs => return Left::ClockRuns,
                Phase::Gathers => {
                    if self.change(word, Word { joined: word.joined - 1, ..word }) {
                        return Left::ClockRuns;
                    }
                }
                Phase::Stands => {
                    if self.change(word, Word { phase: Phase::Starts, ..word }) {
                        return Left::StartsClock;
                    }
                }
                Phase::Starts => hint::spin_loop(),
            }
        }
    }

    /// The caller, told to start the clock ([`Left::StartsClock`]), has:
    /// the round `round` is over.
    pub fn started(&self, round: u32) {
        self.set(round, Phase::Runs);
    }

    /// Whether the round `round` is over and the clock runs.
    pub fn is_over(&self, round: u32) -> bool {
        let word = self.load();
        word.round != round || word.phase == Phase::Runs
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::AtomicBool;
    use std::thread;

    use super::*;

    #[test]
    fn the_word_keeps_its_parts_apart() {
        for phase in [Phase::Runs, Phase::Gathers, Phase::Stands, Phase::Starts] {
            for (round, joins, joined) in [(0, 0, 0), (1, 1, 1), (u32::MAX, JOINS_MASK, u16::MAX)] {
                let word = Word { round, joins, phase, joined };
                assert_eq!(Word::unpack(word.pack()), word);
            }
        }
    }

    #[test]
    fn the_leader_stops_the_clock_once_all_others_have_joined() {
        let rounds = Rounds::new();
        assert_eq!(rounds.gathers(), None);
        let round = rounds.ask();
        assert_eq!(rounds.gathers(), Some(round));
        assert_eq!(rounds.join(round), Some(1));
        assert!(!rounds.stand(round, 2, || ()));
        assert_eq!(rounds.join(round), Some(2));
        assert!(rounds.stand(round, 2, || ()));
        assert!(!rounds.is_over(round));
        // Nobody joins a clock that stands.
        assert_eq!((rounds.gathers(), rounds.join(round)), (None, None));
        assert_eq!(rounds.leave(round), Left::StartsClock);
        rounds.started(round);
        assert!(rounds.is_over(round));
        assert_eq!(rounds.leave(round), Left::ClockRuns);
    }

    #[test]
    fn a_machine_of_one_cpu_has_no_one_to_wait_for() {
        let rounds = Rounds::new();
        let round = rounds.ask();
        assert!(rounds.stand(round, 0, || ()));
        assert_eq!(rounds.leave(round), Left::StartsClock);
        rounds.started(round);
        assert!(rounds.is_over(round));
    }

    #[test]
    fn a_cpu_that_leaves_while_others_gather_may_join_again() {
        let rounds = Rounds::new();
        let round = rounds.ask();
        assert_eq!(rounds.join(round), Some(1));
        assert_eq!(rounds.leave(round), Left::ClockRuns);
        assert!(!rounds.stand(round, 1, || ()));
        assert_eq!(rounds.join(round), Some(1));
        assert!(rounds.stand(round, 1, || ()));
    }

    #[test]
    fn a_cpu_late_to_leave_a_round_is_not_counted_out_of_the_next() {
        let rounds = Rounds::new();
        let first = rounds.ask();
        assert_eq!(rounds.join(first), Some(1));
        assert!(rounds.give_up(first));
        assert!(!rounds.give_up(first));
        let second = rounds.ask();
        assert_ne!(first, second);
        assert_eq!(rounds.join(second), Some(1));
        assert_eq!(rounds.leave(first), Left::ClockRuns);
        assert!(rounds.stand(second, 1, || ()));
        // Nor does one that still thinks of the first round join this one.
        assert_eq!(rounds.join(first), None);
    }

    #[test]
    fn round_numbers_are_never_0() {
        let rounds = Rounds::new();
        rounds.set(u32::MAX, Phase::Runs);
        assert_eq!(rounds.ask(), 1);
    }

    #[test]
    fn a_cpu_that_ran_while_the_leader_noted_the_time_keeps_the_clock_going() {
        let rounds = Rounds::new();
        let round = rounds.ask();
        assert_eq!(rounds.join(round), Some(1));
        let ran_and_joined_again = || {
            assert_eq!(rounds.leave(round), Left::ClockRuns);
            assert_eq!(rounds.join(round), Some(1));
        };
        assert!(!rounds.stand(round, 1, ran_and_joined_again));
        assert!(rounds.stand(round, 1, || ()));
    }

    /// Threads as CPUs, which join and leave as interrupts would have them,
    /// while a leader asks for round after round. Each reads the clock
    /// whenever it runs, and none ever reads less than another has read.
    #[test]
    fn the_clock_never_runs_back_and_stands_only_while_every_cpu_rests() {
        const OTHERS: u16 = 3;
        const STANDS: usize = 2_000;

        /// A counter that runs on whatever happens, and the clock on it.
        #[derive(Default)]
        struct Machine {
            rounds: Rounds,
            counter: AtomicU64,
            start: AtomicU64,
            stood_at: AtomicU64,
            latest: AtomicU64,
        }

        impl Machine {
            fn counter(&self) -> u64 {
                self.counter.fetch_add(1, Ordering::SeqCst)
            }

            fn read_clock(&self) {
                let latest = self.latest.load(Ordering::SeqCst);
                let now = self.counter() - self.start.load(Ordering::SeqCst);
                assert!(now >= latest, "the clock ran back from {latest} to {now}");
                self.latest.fetch_max(now, Ordering::SeqCst);
            }

            fn leave(&self, round: u32) {
                if self.rounds.leave(round) == Left::StartsClock {
                    let stood = self.counter() - self.stood_at.load(Ordering::SeqCst);
                    self.start.fetch_add(stood, Ordering::SeqCst);
                    self.rounds.started(round);
                }
                self.read_clock();
            }
        }

        let machine = Machine::default();
        let done = AtomicBool::new(false);
        thread::scope(|scope| {
            for _ in 0..OTHERS {
                scope.spawn(|| {
                    while !done.load(Ordering::SeqCst) {
                        machine.read_clock();
                        if let Some(round) = machine.rounds.gathers()
                            && machine.rounds.join(round).is_some()
                        {
                            thread::yield_now();
                            machine.leave(round);
                        }
                    }
                });
            }
            let mut stands = 0;
            while stands < STANDS {
                let round = machine.rounds.ask();
                let note = || machine.stood_at.store(machine.counter(), Ordering::SeqCst);
                let stood = (0..1_000).any(|_| {
                    thread::yield_now();
                    machine.rounds.stand(round, OTHERS, note)
                });
                if stood {
                    stands += 1;
                    machine.leave(round);
                } else {
                    machine.rounds.give_up(round);
                }
                assert!(machine.rounds.is_over(round));
                machine.read_clock();
            }
            done.store(true, Ordering::SeqCst);
        });
    }
}
