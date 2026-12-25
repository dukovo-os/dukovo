// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Whether the end of the machine hangs (ADR 0947).
//!
//! As the machine powers off, restarts or halts, one thread writes the
//! filesystems back and quiets the devices, and another looks at it once a
//! second and gives what it sees to an [`EndWatch`]. An end that is only
//! slow must never be cut short, as that loses what people wrote. So the
//! watch takes one to hang only once nothing has been at work that it may
//! wait for, all of its patience long: then every thread waits for another,
//! and no more would be written however long the machine stayed on. Once the
//! disks are shut down nothing can be lost, and an end that comes no
//! further then hangs too.
//!
//! The patience is a number of looks, not a time. A virtual machine may
//! stand still for minutes, and a busy host or a slow console may keep the
//! looks apart: whatever the clock says then, each look gave the other
//! threads a second to run. A look that comes sooner after the last, as when
//! the thread that looks is woken for something else, does not count.

/// How long after a look the next one counts, in nanoseconds.
pub const LOOK_NS: u64 = 1_000_000_000;

/// What is seen of the end at a look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// When it was, in nanoseconds.
    pub at_ns: u64,
    /// The end's steps done and the requests the disks have handed back:
    /// more than before whenever the end comes on.
    pub done: u64,
    /// The requests the disks have in hand. Their drivers give up in time
    /// one that a disk does not answer, if they can.
    pub in_hand: u64,
    /// Nanoseconds the thread that ends the machine has run. One that waits
    /// for a device with a limit of its own wakes now and then.
    pub ran_ns: u64,
    /// Nanoseconds the other threads have run, but the one that looks.
    pub others_ns: u64,
    /// Whether a CPU leaves a thread that is ready alone, as a virtual CPU
    /// that its host does not run.
    pub starved: bool,
    /// Whether the filesystems are written back and the disks shut down.
    pub written: bool,
}

impl Look {
    /// Whether something was at work since the look `before` that the end
    /// may wait for. The other threads were if they ran for over half the time,
    /// all CPUs' added up: half of what one that computes does, and far more
    /// than those that wake now and then on a machine at rest.
    fn at_work_since(&self, before: &Look) -> bool {
        self.done != before.done
            || self.in_hand != 0
            || self.ran_ns != before.ran_ns
            || self.starved
            || self.others_ns.saturating_sub(before.others_ns)
                > self.at_ns.saturating_sub(before.at_ns) / 2
    }
}

/// How the end is getting on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Going {
    /// It came on since the last look.
    On,
    /// It did not, and has patience left, or its slowness is told of; or it
    /// is too soon to say.
    Waits,
    /// It has come no further for all the patience, for the first time, but
    /// something is at work.
    Slow,
    /// It has come no further, and ending the machine loses nothing.
    Hangs,
}

/// Watches one end of the machine.
#[derive(Debug)]
pub struct EndWatch {
    patience: u32,
    before: Look,
    /// The looks in a row at which it had come no further, and at which
    /// nothing had been at work.
    no_further: u32,
    at_rest: u32,
    told: bool,
}

impl EndWatch {
    /// A watch that loses patience after `patience` looks, from what is seen
    /// at `first`.
    pub const fn new(patience: u32, first: Look) -> EndWatch {
        EndWatch { patience, before: first, no_further: 0, at_rest: 0, told: false }
    }

    /// How the end is getting on by what is seen `now`.
    pub fn look(&mut self, now: Look) -> Going {
        if now.at_ns.saturating_sub(self.before.at_ns) < LOOK_NS {
            return Going::Waits;
        }
        let came_on = now.done != self.before.done;
        let at_work = now.at_work_since(&self.before);
        self.before = now;
        self.no_further = if came_on { 0 } else { self.no_further.saturating_add(1) };
        self.at_rest = if at_work { 0 } else { self.at_rest.saturating_add(1) };
        if came_on {
            Going::On
        } else if self.no_further < self.patience {
            Going::Waits
        } else if now.written || self.at_rest >= self.patience {
            Going::Hangs
        } else if self.told {
            Going::Waits
        } else {
            self.told = true;
            Going::Slow
        }
    }

    /// For how many looks in a row the end has come no further.
    pub fn no_further(&self) -> u32 {
        self.no_further
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATIENCE: u32 = 90;

    /// Looks `count` times a second, changing what is seen with `change`,
    /// and returns what the last look found, after checking that none before
    /// it found anything but `Going::Waits`.
    fn waits(watch: &mut EndWatch, look: &mut Look, count: u32, change: fn(&mut Look)) -> Going {
        let mut next = || {
            look.at_ns += LOOK_NS;
            change(look);
            watch.look(*look)
        };
        for n in 1..count {
            assert_eq!(next(), Going::Waits, "look {n} of {count}");
        }
        next()
    }

    #[test]
    fn an_end_with_nothing_at_work_hangs_once_patience_is_lost() {
        let mut look = Look { done: 7, ran_ns: 5, others_ns: 9, ..Look::default() };
        let mut watch = EndWatch::new(PATIENCE, look);
        // The threads that wake now and then on a machine at rest.
        let at_rest = |look: &mut Look| look.others_ns += LOOK_NS / 10;
        assert_eq!(waits(&mut watch, &mut look, PATIENCE, at_rest), Going::Hangs);
        assert_eq!(watch.no_further(), PATIENCE);
    }

    #[test]
    fn an_end_that_something_is_at_work_for_is_told_of_once_and_never_hangs() {
        let at_work: [fn(&mut Look); 5] = [
            |look| look.in_hand = 1,
            |look| look.ran_ns += 1,
            |look| look.others_ns += LOOK_NS / 4 * 3,
            |look| look.starved = true,
            // The disk that has requests changes from look to look.
            |look| look.in_hand = look.in_hand % 3 + 1,
        ];
        for (n, change) in at_work.into_iter().enumerate() {
            let mut look = Look::default();
            let mut watch = EndWatch::new(PATIENCE, look);
            assert_eq!(waits(&mut watch, &mut look, PATIENCE, change), Going::Slow, "{n}");
            assert_eq!(waits(&mut watch, &mut look, 10_000, change), Going::Waits, "{n}");
            // Once that ends, the patience starts afresh.
            (look.in_hand, look.starved) = (0, false);
            let still = waits(&mut watch, &mut look, PATIENCE, |_| ());
            assert_eq!(still, Going::Hangs, "{n}");
        }
    }

    #[test]
    fn one_look_with_something_at_work_starts_the_patience_afresh() {
        let mut look = Look::default();
        let mut watch = EndWatch::new(PATIENCE, look);
        assert_eq!(waits(&mut watch, &mut look, PATIENCE - 1, |_| ()), Going::Waits);
        assert_eq!(waits(&mut watch, &mut look, 1, |look| look.ran_ns += 1), Going::Slow);
        assert_eq!(waits(&mut watch, &mut look, PATIENCE, |_| ()), Going::Hangs);
    }

    #[test]
    fn looks_less_than_a_second_apart_take_no_patience() {
        let mut look = Look::default();
        let mut watch = EndWatch::new(PATIENCE, look);
        assert_eq!(waits(&mut watch, &mut look, PATIENCE - 1, |_| ()), Going::Waits);
        // NMIs that wake the thread again and again.
        for _ in 0..1000 {
            look.at_ns += LOOK_NS / 1001;
            assert_eq!(watch.look(look), Going::Waits);
        }
        assert_eq!(watch.no_further(), PATIENCE - 1);
        // What happens between two that count is seen at the second.
        look.done += 1;
        assert_eq!(watch.look(look), Going::Waits);
        look.at_ns += LOOK_NS;
        assert_eq!(watch.look(look), Going::On);
    }

    #[test]
    fn a_minute_between_two_looks_is_one_look() {
        let mut look = Look::default();
        let mut watch = EndWatch::new(PATIENCE, look);
        // The report goes to a slow console, or the machine's host is busy.
        let minute = |look: &mut Look| {
            look.at_ns += 60 * LOOK_NS;
            look.others_ns += LOOK_NS;
        };
        assert_eq!(waits(&mut watch, &mut look, PATIENCE, minute), Going::Hangs);
    }

    #[test]
    fn an_end_that_comes_on_now_and_then_is_left_alone() {
        let mut look = Look::default();
        let mut watch = EndWatch::new(PATIENCE, look);
        for _ in 0..100 {
            assert_eq!(waits(&mut watch, &mut look, PATIENCE - 1, |_| ()), Going::Waits);
            assert_eq!(waits(&mut watch, &mut look, 1, |look| look.done += 1), Going::On);
        }
    }

    #[test]
    fn with_the_disks_shut_down_an_end_that_comes_no_further_hangs_whatever_runs() {
        let mut look = Look::default();
        let mut watch = EndWatch::new(PATIENCE, look);
        look.written = true;
        assert_eq!(waits(&mut watch, &mut look, 1, |look| look.done += 1), Going::On);
        let firmware = |look: &mut Look| look.ran_ns += LOOK_NS;
        assert_eq!(waits(&mut watch, &mut look, PATIENCE, firmware), Going::Hangs);
    }
}
