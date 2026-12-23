// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Timers that expire again and again, and what a look of the kernel's
//! threads at one does: a process's interval timers and POSIX timers
//! ([`Timer`]) and timer files ([`Counted`], Linux's timerfd).
//!
//! A timer whose expiry nobody has taken yet, its signal pending or its
//! count not read, has nothing more to say: as on Linux it waits for that,
//! and the thread that looks at the timers does not look at it meanwhile.
//! So how often a timer keeps the thread busy is bounded by how often its
//! program takes what it says, however short its interval. What it missed
//! is counted from the clock when it is taken.

/// The least a timer whose signal went nowhere waits to expire again, so
/// that one with a short interval does not keep the timer thread busy.
pub const DROPPED_NS: u64 = 1_000_000;

/// A timer of a process: one of `setitimer`'s, or the time of one of
/// `timer_create`'s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timer {
    /// When it expires (0: never), on the clock it counts.
    pub expires: u64,
    /// How long after expiring it expires again (0: it does not).
    pub interval: u64,
}

/// What a look at the real interval timer finds ([`Timer::look`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// It is not set.
    Off,
    /// It expires then.
    At(u64),
    /// It has expired: its signal goes.
    Fire,
    /// It has expired and its signal is pending: it waits for that to be
    /// taken ([`Timer::taken`]).
    Held,
}

impl Timer {
    /// A timer that is not set.
    pub const OFF: Timer = Timer { expires: 0, interval: 0 };

    /// Set to expire next after `now`, by its interval from when it last
    /// expired, but not before `soonest`; off if it has no interval.
    /// Returns how many expiries it missed.
    pub fn next_after(&mut self, now: u64, soonest: u64) -> u64 {
        let Some(missed) = now.saturating_sub(self.expires).checked_div(self.interval) else {
            *self = Timer::OFF;
            return 0;
        };
        let expires = self.expires.saturating_add((missed + 1).saturating_mul(self.interval));
        self.expires = expires.max(soonest);
        missed
    }

    /// Looks at the real interval timer at `now`, `pending` being whether
    /// SIGALRM is pending: one that fires is set for its next expiry, those
    /// it missed counting once.
    pub fn look(&mut self, now: u64, pending: bool) -> Look {
        match self.expires {
            0 => Look::Off,
            expires if now < expires => Look::At(expires),
            _ if pending && self.interval != 0 => Look::Held,
            _ => {
                self.next_after(now, 0);
                Look::Fire
            }
        }
    }

    /// The real interval timer's signal was taken at `now`: one that waited
    /// for that is set for its next expiry. Returns when the timer thread
    /// must look at it, if it must.
    pub fn taken(&mut self, now: u64) -> Option<u64> {
        if self.expires == 0 || now < self.expires || self.interval == 0 {
            return None;
        }
        self.next_after(now, 0);
        Some(self.expires)
    }

    /// The real interval timer's signal went nowhere at `now`, ignored or
    /// dropped while it was pending: it expires again, but not at once.
    /// Returns when the timer thread must look at it, if it must.
    pub fn dropped(&mut self, now: u64) -> Option<u64> {
        if self.expires == 0 {
            return None;
        }
        let soonest = now.saturating_add(DROPPED_NS);
        if self.expires <= now {
            self.next_after(now, soonest);
        } else {
            self.expires = self.expires.max(soonest);
        }
        (self.expires != 0).then_some(self.expires)
    }
}

/// What a timer file is set to, and what has happened to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counted {
    /// When it expires next, on the clock it counts: a realtime timer's is
    /// a time of day in nanoseconds since 1970. `None` when it is not set,
    /// or was set to expire once and has.
    pub expires: Option<u64>,
    /// How long after expiring it expires again (0: it does not).
    pub interval_ns: u64,
    /// How many times it has expired since it was last read or set.
    pub ticks: u64,
    /// Whether setting the wall clock cancels it: it was set absolute on
    /// the realtime clock with cancel_on_set.
    pub cancel_on_set: bool,
    /// The wall clock was set since it was last read or set.
    pub cancelled: bool,
}

/// What a read of a timer file takes ([`Counted::take`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    /// It had expired this many times.
    Ticks(u64),
    /// The wall clock was set under it.
    Cancelled,
    /// Nothing yet.
    Nothing,
}

impl Counted {
    /// Counts the expiries that are due, `now` being what the timer's clock
    /// reads: returns whether there were any. An interval makes the next
    /// expiry after now, as [`Timer::next_after`] does; expiries missed
    /// meanwhile count once each.
    pub fn advance(&mut self, now: u64) -> bool {
        let Some(expires) = self.expires.filter(|&expires| now >= expires) else {
            return false;
        };
        match (now - expires).checked_div(self.interval_ns) {
            None => {
                self.ticks = self.ticks.saturating_add(1);
                self.expires = None;
            }
            Some(missed) => {
                self.ticks = self.ticks.saturating_add(missed.saturating_add(1));
                let next = missed.saturating_add(1).saturating_mul(self.interval_ns);
                self.expires = Some(expires.saturating_add(next));
            }
        }
        true
    }

    /// The thread's look at it, `now` being what its clock reads: whether
    /// it counted an expiry, which readers and pollers are told of, and
    /// when it expires next, on the timer's clock. `None` for that when the
    /// thread need not look before a read or a new setting has it look
    /// again: an expiry is counted that nobody has read. The look that
    /// counts the first gives the next one's time all the same, so that a
    /// program that reads each before the next wakes the thread for none.
    pub fn look(&mut self, now: u64) -> (bool, Option<u64>) {
        if self.ticks > 0 {
            return (false, None);
        }
        (self.advance(now), self.expires)
    }

    /// Takes what a read at `now` takes, and gives when the thread must
    /// look at the timer again, if it might not have been going to.
    pub fn take(&mut self, now: u64) -> (Taken, Option<u64>) {
        self.advance(now);
        let taken = if self.cancelled {
            self.cancelled = false;
            self.ticks = 0;
            Taken::Cancelled
        } else if self.ticks > 0 {
            Taken::Ticks(core::mem::take(&mut self.ticks))
        } else {
            return (Taken::Nothing, None);
        };
        (taken, self.expires)
    }

    /// Whether a read would find something.
    pub fn readable(&self) -> bool {
        self.ticks > 0 || self.cancelled
    }

    /// How long until it expires (0: it will not) and its interval, `now`
    /// being what its clock read before the state was locked. A timer due
    /// now is a nanosecond off, never 0, so that setting it again with what
    /// was read does not turn it off.
    pub fn left(&self, now: u64) -> (u64, u64) {
        let value = self.expires.map_or(0, |expires| expires.saturating_sub(now).max(1));
        (value, self.interval_ns)
    }
}
