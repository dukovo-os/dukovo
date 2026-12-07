// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! A resource domain's CPU quota (ADR 0940), after Linux's cgroup v2
//! `cpu.max` and `cpu.max.burst`: at most a quota of CPU time in each
//! period, for the domain's threads and those of the domains below it
//! together, on every CPU.
//!
//! The time left in the period is a pool. A CPU running a thread of a
//! capped domain takes a grant of up to [`GRANT_NS`] from the pool at a
//! time ([`Bandwidth::take`]), and gives back what it did not use when it
//! switches to another domain's thread ([`Bandwidth::give_back`]). A pool
//! that is empty when a grant is asked for throttles the domain: its
//! threads wait on their way back to user mode until the period ends.
//!
//! The pool is refilled lazily, by whoever looks first after a period has
//! ended, for every period that has ended since ([`Bandwidth::refill`]):
//! `pool = min(pool + periods × quota, quota + burst)`, which is what
//! refilling once a period gives. So unused time, up to the burst, carries
//! over to later periods, as on Linux. A CPU that runs past its grant
//! before its timer fires takes the overrun from the pool, which may go
//! below zero; the next period repays it.
//!
//! [`Counts`] keeps what Linux's `cpu.stat` shows of the quota: the
//! periods the domain ran in, those it was throttled in and for how long,
//! and those it used more than its quota in and by how much.

/// The shortest period, as Linux allows it.
pub const PERIOD_MIN_NS: u64 = 1_000_000;
/// The longest period, as Linux allows it.
pub const PERIOD_MAX_NS: u64 = 1_000_000_000;
/// The period a quota has unless it is given another, as on Linux.
pub const PERIOD_DEFAULT_NS: u64 = 100_000_000;
/// The smallest quota, as Linux allows it.
pub const QUOTA_MIN_NS: u64 = 1_000_000;
/// The most a quota and its burst may be together: Linux's 2^44
/// microseconds.
pub const QUOTA_BURST_MAX_NS: u64 = (1 << 44) * 1000;
/// What a CPU takes from a pool at a time, as Linux's
/// `sched_cfs_bandwidth_slice_us` defaults to.
pub const GRANT_NS: u64 = 5_000_000;

/// A quota of CPU time in each period, and how much of what a period
/// leaves unused carries over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quota {
    quota_ns: u64,
    period_ns: u64,
    burst_ns: u64,
}

/// Why [`Quota::new`] refused a quota.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaError {
    /// The period is shorter than [`PERIOD_MIN_NS`] or longer than
    /// [`PERIOD_MAX_NS`].
    Period,
    /// The quota is smaller than [`QUOTA_MIN_NS`].
    Quota,
    /// The burst is larger than the quota, or the two together are larger
    /// than [`QUOTA_BURST_MAX_NS`].
    Burst,
}

impl Quota {
    /// A quota of `quota_ns` in each period of `period_ns`, carrying up to
    /// `burst_ns` over, within the limits Linux's `tg_set_cfs_bandwidth`
    /// keeps to.
    ///
    /// # Errors
    ///
    /// [`QuotaError`] says which limit a value is outside.
    pub fn new(quota_ns: u64, period_ns: u64, burst_ns: u64) -> Result<Quota, QuotaError> {
        if !(PERIOD_MIN_NS..=PERIOD_MAX_NS).contains(&period_ns) {
            return Err(QuotaError::Period);
        }
        if quota_ns < QUOTA_MIN_NS {
            return Err(QuotaError::Quota);
        }
        if burst_ns > quota_ns || quota_ns.saturating_add(burst_ns) > QUOTA_BURST_MAX_NS {
            return Err(QuotaError::Burst);
        }
        Ok(Quota { quota_ns, period_ns, burst_ns })
    }

    /// The CPU time it allows each period.
    pub fn quota_ns(&self) -> u64 {
        self.quota_ns
    }

    /// The length of a period.
    pub fn period_ns(&self) -> u64 {
        self.period_ns
    }

    /// The most unused time that carries over.
    pub fn burst_ns(&self) -> u64 {
        self.burst_ns
    }

    /// The most the pool holds: the quota and the burst. Within
    /// [`QUOTA_BURST_MAX_NS`], so within `i64`.
    fn ceiling(&self) -> i64 {
        (self.quota_ns + self.burst_ns) as i64
    }
}

/// What a domain's quota has done, as `cpu.stat` shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Periods that ended with the domain having run in them.
    pub periods: u64,
    /// Periods in which the domain was throttled.
    pub throttled_periods: u64,
    /// How long the domain was throttled, in all.
    pub throttled_ns: u64,
    /// Periods in which the domain used more than its quota, from what
    /// earlier periods left.
    pub bursts: u64,
    /// How much more than its quota it used in those periods, in all.
    pub burst_ns: u64,
}

/// A domain's quota and its pool.
#[derive(Clone, Debug, Default)]
pub struct Bandwidth {
    quota: Option<Quota>,
    /// What is left of the period; below 0 when CPUs ran past their grants.
    pool_ns: i64,
    /// When the period began.
    period_start_ns: u64,
    /// The pool just after the last refill: what was used since is the
    /// difference, for the burst counts.
    refilled_to_ns: i64,
    /// When the domain was throttled, while it is.
    throttled_since_ns: Option<u64>,
    /// Whether a grant was taken this period.
    ran: bool,
    /// Whether the domain was throttled this period.
    throttled_this_period: bool,
    counts: Counts,
}

impl Bandwidth {
    /// Its quota, if it has one.
    pub fn quota(&self) -> Option<Quota> {
        self.quota
    }

    /// Gives it `quota` (or none) at `now`, as Linux's `cpu.max` does: the
    /// pool gains one quota, up to its ceiling, and a new period starts if
    /// the period changed. Its counts are kept.
    pub fn set(&mut self, quota: Option<Quota>, now: u64) {
        let Some(quota) = quota else {
            self.unthrottle(now);
            self.quota = None;
            return;
        };
        let period_changed = self.quota.is_none_or(|old| old.period_ns != quota.period_ns);
        if self.quota.is_some() {
            self.refill(now);
        } else {
            self.pool_ns = 0;
        }
        self.quota = Some(quota);
        if period_changed {
            self.period_start_ns = now;
        }
        self.pool_ns = self.pool_ns.saturating_add(quota.quota_ns as i64).min(quota.ceiling());
        self.refilled_to_ns = self.pool_ns;
        if self.pool_ns > 0 {
            self.unthrottle(now);
        }
    }

    /// Refills the pool for the periods that have ended by `now`, and
    /// counts them. Returns whether the domain may run: it has no quota,
    /// or time left.
    pub fn refill(&mut self, now: u64) -> bool {
        let Some(quota) = self.quota else { return true };
        let elapsed = now.saturating_sub(self.period_start_ns);
        let ended = elapsed / quota.period_ns;
        if ended > 0 {
            self.end_periods(&quota, ended);
        }
        self.pool_ns > 0
    }

    /// Ends `ended` periods: counts the first, in which the domain may
    /// have run, and refills the pool for all of them.
    fn end_periods(&mut self, quota: &Quota, ended: u64) {
        let used = self.refilled_to_ns.saturating_sub(self.pool_ns);
        if self.ran {
            self.counts.periods += 1;
        }
        if self.throttled_this_period {
            self.counts.throttled_periods += 1;
        }
        let quota_ns = quota.quota_ns as i64;
        if used > quota_ns {
            self.counts.bursts += 1;
            self.counts.burst_ns += (used - quota_ns) as u64;
        }
        // Periods are at least 1 ms long and quotas within 2^54 ns, so a
        // refill of every period since the clock started fits in `i64`;
        // saturating keeps it so for a clock that jumps.
        let gained = quota_ns.saturating_mul(i64::try_from(ended).unwrap_or(i64::MAX));
        self.pool_ns = self.pool_ns.saturating_add(gained).min(quota.ceiling());
        self.refilled_to_ns = self.pool_ns;
        self.period_start_ns += ended * quota.period_ns;
        self.ran = false;
        self.throttled_this_period = false;
        if self.pool_ns > 0 {
            self.unthrottle(self.period_start_ns);
        } else {
            self.throttled_this_period = self.throttled_since_ns.is_some();
        }
    }

    /// Takes a grant at `now` for a CPU that ran `overrun_ns` past its
    /// last one: the overrun first, then up to [`GRANT_NS`] of what is
    /// left. Returns the grant, 0 when the pool is empty, which throttles
    /// the domain; `None` when the domain has no quota.
    pub fn take(&mut self, now: u64, overrun_ns: u64) -> Option<u64> {
        let quota = self.quota?;
        self.pool_ns = self.pool_ns.saturating_sub(i64::try_from(overrun_ns).unwrap_or(i64::MAX));
        self.refill(now);
        self.ran = true;
        if self.pool_ns <= 0 {
            self.throttled_since_ns.get_or_insert(now);
            self.throttled_this_period = true;
            return Some(0);
        }
        // Positive, so it converts.
        let grant = (self.pool_ns as u64).min(GRANT_NS).min(quota.quota_ns);
        self.pool_ns -= grant as i64;
        Some(grant)
    }

    /// Gives back `left_ns` of a grant that a CPU did not use. A grant
    /// taken in a period that has ended since goes back to the new one,
    /// within its ceiling.
    pub fn give_back(&mut self, left_ns: u64) {
        let Some(quota) = self.quota else { return };
        let left = i64::try_from(left_ns).unwrap_or(i64::MAX);
        self.pool_ns = self.pool_ns.saturating_add(left).min(quota.ceiling());
    }

    /// Whether the domain is throttled: its pool was empty when a grant
    /// was asked for, and no refill has come since.
    pub fn throttled(&self) -> bool {
        self.throttled_since_ns.is_some()
    }

    /// When the period ends; `u64::MAX` with no quota.
    pub fn period_end_ns(&self) -> u64 {
        match self.quota {
            Some(quota) => self.period_start_ns.saturating_add(quota.period_ns),
            None => u64::MAX,
        }
    }

    /// Its counts at `now`, a throttle still going on included.
    pub fn counts(&self, now: u64) -> Counts {
        let mut counts = self.counts;
        if let Some(since) = self.throttled_since_ns {
            counts.throttled_ns += now.saturating_sub(since);
        }
        counts
    }

    /// Ends a throttle at `at`.
    fn unthrottle(&mut self, at: u64) {
        if let Some(since) = self.throttled_since_ns.take() {
            self.counts.throttled_ns += at.saturating_sub(since);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    fn capped(quota_ms: u64, period_ms: u64, burst_ms: u64) -> Bandwidth {
        let mut bandwidth = Bandwidth::default();
        let quota = Quota::new(quota_ms * MS, period_ms * MS, burst_ms * MS).unwrap();
        bandwidth.set(Some(quota), 0);
        bandwidth
    }

    /// Takes grants at `now` until the pool is empty; returns what they
    /// came to.
    fn drain(bandwidth: &mut Bandwidth, now: u64) -> u64 {
        let mut taken = 0;
        while let Some(grant) = bandwidth.take(now, 0)
            && grant > 0
        {
            taken += grant;
        }
        taken
    }

    #[test]
    fn quotas_outside_linuxs_limits_are_refused() {
        assert_eq!(Quota::new(MS, MS - 1, 0), Err(QuotaError::Period));
        assert_eq!(Quota::new(MS, PERIOD_MAX_NS + 1, 0), Err(QuotaError::Period));
        assert_eq!(Quota::new(MS - 1, 100 * MS, 0), Err(QuotaError::Quota));
        assert_eq!(Quota::new(2 * MS, 100 * MS, 3 * MS), Err(QuotaError::Burst));
        assert_eq!(Quota::new(QUOTA_BURST_MAX_NS, PERIOD_MAX_NS, 1), Err(QuotaError::Burst));
        assert!(Quota::new(MS, MS, MS).is_ok());
        assert!(Quota::new(QUOTA_BURST_MAX_NS, PERIOD_MAX_NS, 0).is_ok());
    }

    #[test]
    fn a_period_gives_its_quota_in_grants_and_then_throttles() {
        let mut bandwidth = capped(12, 100, 0);
        assert_eq!(drain(&mut bandwidth, MS), 12 * MS);
        assert!(bandwidth.throttled());
        assert_eq!(bandwidth.take(2 * MS, 0), Some(0));
    }

    #[test]
    fn a_grant_is_at_most_grant_ns() {
        let mut bandwidth = capped(50, 100, 0);
        assert_eq!(bandwidth.take(0, 0), Some(GRANT_NS));
    }

    #[test]
    fn the_period_end_refills_and_ends_the_throttle() {
        let mut bandwidth = capped(10, 100, 0);
        drain(&mut bandwidth, 5 * MS);
        assert!(bandwidth.throttled());
        assert!(!bandwidth.refill(99 * MS));
        assert!(bandwidth.refill(100 * MS));
        assert!(!bandwidth.throttled());
        let counts = bandwidth.counts(100 * MS);
        assert_eq!(counts.throttled_ns, 95 * MS);
        assert_eq!(counts.periods, 1);
        assert_eq!(counts.throttled_periods, 1);
        assert_eq!(bandwidth.period_end_ns(), 200 * MS);
    }

    #[test]
    fn unused_time_carries_over_up_to_the_burst() {
        let mut bandwidth = capped(10, 100, 4);
        // Three idle periods carry over 4 ms at most.
        bandwidth.refill(300 * MS);
        assert_eq!(drain(&mut bandwidth, 300 * MS), 14 * MS);
        bandwidth.refill(400 * MS);
        let counts = bandwidth.counts(400 * MS);
        assert_eq!(counts.bursts, 1);
        assert_eq!(counts.burst_ns, 4 * MS);
        assert_eq!(counts.periods, 1);
    }

    #[test]
    fn an_overrun_is_repaid_by_the_next_period() {
        let mut bandwidth = capped(10, 100, 0);
        drain(&mut bandwidth, MS);
        // A CPU ran 3 ms past its grant before its timer fired.
        assert_eq!(bandwidth.take(MS, 3 * MS), Some(0));
        bandwidth.refill(100 * MS);
        assert_eq!(drain(&mut bandwidth, 100 * MS), 7 * MS);
    }

    #[test]
    fn time_given_back_serves_the_domain_again() {
        let mut bandwidth = capped(10, 100, 0);
        let grant = bandwidth.take(0, 0).unwrap();
        bandwidth.give_back(grant);
        assert_eq!(drain(&mut bandwidth, MS), 10 * MS);
    }

    #[test]
    fn a_grant_given_back_after_a_refill_stays_within_the_ceiling() {
        let mut bandwidth = capped(10, 100, 0);
        let grant = bandwidth.take(0, 0).unwrap();
        bandwidth.refill(100 * MS);
        bandwidth.give_back(grant);
        assert_eq!(drain(&mut bandwidth, 100 * MS), 10 * MS);
    }

    #[test]
    fn setting_a_quota_again_adds_one_quota_and_keeps_the_period() {
        let mut bandwidth = capped(10, 100, 0);
        drain(&mut bandwidth, 10 * MS);
        bandwidth.set(Quota::new(20 * MS, 100 * MS, 0).ok(), 50 * MS);
        assert!(!bandwidth.throttled());
        assert_eq!(bandwidth.period_end_ns(), 100 * MS);
        assert_eq!(drain(&mut bandwidth, 50 * MS), 20 * MS);
        assert_eq!(bandwidth.counts(50 * MS).throttled_ns, 40 * MS);
    }

    #[test]
    fn a_new_period_length_starts_a_period() {
        let mut bandwidth = capped(10, 100, 0);
        bandwidth.set(Quota::new(10 * MS, 50 * MS, 0).ok(), 30 * MS);
        assert_eq!(bandwidth.period_end_ns(), 80 * MS);
    }

    #[test]
    fn taking_the_quota_away_ends_the_throttle_and_keeps_the_counts() {
        let mut bandwidth = capped(10, 100, 0);
        drain(&mut bandwidth, 0);
        bandwidth.set(None, 30 * MS);
        assert!(!bandwidth.throttled());
        assert_eq!(bandwidth.take(40 * MS, 0), None);
        assert!(bandwidth.refill(40 * MS));
        assert_eq!(bandwidth.counts(40 * MS).throttled_ns, 30 * MS);
    }

    #[test]
    fn periods_without_a_grant_are_not_counted() {
        let mut bandwidth = capped(10, 100, 0);
        bandwidth.refill(1000 * MS);
        assert_eq!(bandwidth.counts(1000 * MS), Counts::default());
    }

    #[test]
    fn a_domain_still_in_debt_after_a_period_stays_throttled() {
        let mut bandwidth = capped(10, 100, 0);
        drain(&mut bandwidth, 0);
        assert_eq!(bandwidth.take(MS, 25 * MS), Some(0));
        assert!(!bandwidth.refill(100 * MS));
        assert!(bandwidth.throttled());
        assert!(bandwidth.refill(300 * MS));
        let counts = bandwidth.counts(300 * MS);
        assert_eq!(counts.throttled_periods, 2);
        assert_eq!(counts.throttled_ns, 300 * MS);
    }
}
