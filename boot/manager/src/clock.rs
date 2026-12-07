// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The menu's clock: how much time passed between two looks at the keys,
//! from the processor's time-stamp counter, so that the countdown, the
//! hidden second and the other waits of the menu last what they say.
//!
//! The menu looks at its keys about every 10 ms, waiting on a periodic
//! timer event in between. A firmware's timer can tick far slower: one
//! that keeps the PC's old timer rate, 18.2 Hz, signals a 10 ms event
//! every 55 ms, and a countdown that counted its looks as 10 ms each ran
//! 5.5 times slow there. So each look counts the time the counter says.
//! The program reads the counter and measures its rate (`times.rs`); a
//! machine whose rate cannot be measured counts each look as the time it
//! is meant to take.

/// The time between looks, counted from the counter.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    /// The counter's rate in cycles a second, if it was measured.
    hertz: Option<u64>,
    /// The counter at the last look.
    last: u64,
    /// The cycles since the last look not yet counted: less than a
    /// millisecond's.
    carry: u64,
}

impl Clock {
    /// A clock whose counter, at `hertz` cycles a second, reads `now`.
    #[must_use]
    pub fn new(hertz: Option<u64>, now: u64) -> Clock {
        Clock { hertz, last: now, carry: 0 }
    }

    /// The whole milliseconds since the last look, with the counter at
    /// `now`. What is left of a millisecond counts at the next look, so
    /// that no time is lost however short the looks are. Without a
    /// measured rate it is `unmeasured_ms`, the time a look is meant to
    /// take.
    pub fn elapsed_ms(&mut self, now: u64, unmeasured_ms: u32) -> u32 {
        let cycles = now.saturating_sub(self.last).saturating_add(self.carry);
        self.last = now;
        let Some(hertz) = self.hertz else { return unmeasured_ms };
        // A counter slower than 1 kHz, which no x86 processor has, counts
        // a cycle as a millisecond rather than divide by zero.
        let per_ms = (hertz / 1000).max(1);
        self.carry = cycles % per_ms;
        u32::try_from(cycles / per_ms).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2 GHz counter: 2,000,000 cycles a millisecond.
    const HERTZ: u64 = 2_000_000_000;
    const MS: u64 = 2_000_000;

    #[test]
    fn a_look_on_a_slow_timer_counts_the_time_it_took() {
        let mut clock = Clock::new(Some(HERTZ), 1000);
        // Looks 55 ms apart, as on a firmware whose timer ticks at 18.2 Hz:
        // 10 s of countdown is 182 looks, not 1000.
        let mut now = 1000;
        let mut counted = 0;
        for _ in 0..182 {
            now += 55 * MS;
            counted += clock.elapsed_ms(now, 10);
        }
        assert_eq!(counted, 10_010);
    }

    #[test]
    fn what_is_left_of_a_millisecond_counts_at_the_next_look() {
        let mut clock = Clock::new(Some(HERTZ), 0);
        // Looks of 0.6 ms each: 10 of them are 6 ms, though none alone is
        // a whole millisecond more than the one before.
        let counted: u32 = (1..=10).map(|look| clock.elapsed_ms(look * 6 * MS / 10, 10)).sum();
        assert_eq!(counted, 6);
    }

    #[test]
    fn without_a_rate_each_look_counts_as_its_meant_time() {
        let mut clock = Clock::new(None, 0);
        assert_eq!(clock.elapsed_ms(123_456_789, 10), 10);
        assert_eq!(clock.elapsed_ms(987_654_321, 10), 10);
    }

    #[test]
    fn a_counter_that_goes_back_or_runs_slow_never_divides_by_zero() {
        // A counter read back on another processor can be a little behind.
        let mut clock = Clock::new(Some(HERTZ), 5 * MS);
        assert_eq!(clock.elapsed_ms(4 * MS, 10), 0);
        let mut slow = Clock::new(Some(999), 0);
        assert_eq!(slow.elapsed_ms(7, 10), 7);
        assert_eq!(Clock::new(Some(1000), 0).elapsed_ms(u64::MAX, 10), u32::MAX);
    }
}
