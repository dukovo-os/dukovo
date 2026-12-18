// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The time left on the battery, from the power drawn averaged over two
//! minutes. The power a laptop draws jumps with every program that wakes,
//! so one reading says "9 hours" and the next "40 minutes"; the average
//! of two minutes, given only once a minute of the same state has passed,
//! holds still long enough to read.

use std::collections::VecDeque;

use crate::charge::{Charge, State, seconds_at};

/// How far back readings count, in ns.
const WINDOW_NS: u64 = 120_000_000_000;

/// How long the readings of one state must span before a time is given,
/// in ns.
const STEADY_NS: u64 = 60_000_000_000;

/// The most readings kept: one every two seconds fills the window and
/// more would only be dropped by age.
const READINGS_MOST: usize = 64;

/// What the batteries said at one time.
#[derive(Debug)]
struct Reading {
    at_ns: u64,
    state: State,
    on_mains: bool,
    energy_uwh: Option<u64>,
    power_uw: Option<u64>,
}

/// The time left from the power drawn, averaged over two minutes and
/// given only after a minute of steady draw.
#[derive(Debug, Default)]
pub struct Estimate {
    readings: VecDeque<Reading>,
}

impl Estimate {
    /// No readings yet.
    #[must_use]
    pub fn new() -> Estimate {
        Estimate::default()
    }

    /// A reading at `now_ns` on the monotonic clock. A change of state or
    /// of `on_mains` starts the readings afresh: the draw is not steady.
    pub fn add(&mut self, now_ns: u64, charge: &Charge) {
        if self
            .readings
            .back()
            .is_some_and(|last| last.state != charge.state || last.on_mains != charge.on_mains)
        {
            self.readings.clear();
        }
        self.readings.push_back(Reading {
            at_ns: now_ns,
            state: charge.state,
            on_mains: charge.on_mains,
            energy_uwh: charge.energy_uwh,
            power_uw: charge.power_uw,
        });
        while self.readings.front().is_some_and(|first| too_old(first, now_ns)) {
            self.readings.pop_front();
        }
        while self.readings.len() > READINGS_MOST {
            self.readings.pop_front();
        }
    }

    /// Seconds until empty (discharging) or full (charging) at the power
    /// averaged over the readings of the last 120 s, for `charge` as it
    /// is; `None` until the readings of the same state cover at least
    /// 60 s, and `None` in Full or NotCharging or without energy and
    /// power.
    #[must_use]
    pub fn seconds(&self, now_ns: u64, charge: &Charge) -> Option<u64> {
        let window: Vec<&Reading> = self
            .readings
            .iter()
            .filter(|r| r.state == charge.state && !too_old(r, now_ns))
            .collect();
        let (first, last) = (window.first()?, window.last()?);
        if last.at_ns.saturating_sub(first.at_ns) < STEADY_NS {
            return None;
        }
        seconds_at(charge, average_power(&window, first, last)?)
    }
}

/// Whether `reading` is older than the window at `now_ns`.
fn too_old(reading: &Reading, now_ns: u64) -> bool {
    now_ns.saturating_sub(reading.at_ns) > WINDOW_NS
}

/// The power drawn over `window` in µW: the mean of the readings that
/// say it, or with none that do, what the energy changed by over the
/// time between `first` and `last`.
fn average_power(window: &[&Reading], first: &Reading, last: &Reading) -> Option<u64> {
    let said: Vec<u64> = window.iter().filter_map(|r| r.power_uw).collect();
    if let Ok(count) = u64::try_from(said.len())
        && count > 0
    {
        return Some(said.iter().sum::<u64>() / count);
    }
    let change = first.energy_uwh?.abs_diff(last.energy_uwh?);
    let span_ns = u128::from(last.at_ns.saturating_sub(first.at_ns));
    // µWh over a time in ns, as µW.
    u64::try_from(u128::from(change) * 3_600_000_000_000 / span_ns).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000_000_000;

    fn discharging(energy: u64, power: Option<u64>) -> Charge {
        Charge {
            percent: 50,
            state: State::Discharging,
            on_mains: false,
            energy_uwh: Some(energy),
            full_uwh: Some(50_000_000),
            power_uw: power,
        }
    }

    #[test]
    fn nothing_is_said_before_a_minute_of_readings() {
        let mut estimate = Estimate::new();
        let now = discharging(20_000_000, Some(10_000_000));
        assert_eq!(estimate.seconds(0, &now), None);
        for second in (0..=58).step_by(2) {
            estimate.add(second * SECOND, &now);
        }
        assert_eq!(estimate.seconds(58 * SECOND, &now), None);
        estimate.add(60 * SECOND, &now);
        // 20 Wh at 10 W: two hours.
        assert_eq!(estimate.seconds(60 * SECOND, &now), Some(7200));
    }

    #[test]
    fn the_power_is_the_mean_of_the_last_two_minutes() {
        let mut estimate = Estimate::new();
        // 20 W for the first minute, which falls out of the window, then 10 W and 30 W.
        for second in (0..60).step_by(10) {
            estimate.add(second * SECOND, &discharging(20_000_000, Some(20_000_000)));
        }
        for (second, power) in [(130, 10_000_000), (160, 10_000_000), (190, 30_000_000)] {
            estimate.add(second * SECOND, &discharging(20_000_000, Some(power)));
        }
        let now = discharging(20_000_000, Some(1));
        // Window 70 s to 190 s: 10, 10 and 30 W average 16.67 W (integer µW).
        let left = estimate.seconds(190 * SECOND, &now).unwrap();
        assert_eq!(left, 20_000_000u64 * 3600 / 16_666_666);
    }

    #[test]
    fn a_change_of_state_or_of_the_mains_starts_afresh() {
        let mut estimate = Estimate::new();
        let draining = discharging(20_000_000, Some(10_000_000));
        for second in [0, 30, 60] {
            estimate.add(second * SECOND, &draining);
        }
        assert!(estimate.seconds(60 * SECOND, &draining).is_some());
        let plugged = Charge { on_mains: true, ..draining };
        estimate.add(61 * SECOND, &plugged);
        assert_eq!(estimate.seconds(61 * SECOND, &draining), None);
        let charging = Charge { state: State::Charging, ..plugged };
        for second in [62, 100, 130] {
            estimate.add(second * SECOND, &charging);
        }
        // 30 Wh to go at 10 W: three hours.
        assert_eq!(estimate.seconds(130 * SECOND, &charging), Some(10_800));
        // Readings of another state do not answer for this one.
        assert_eq!(estimate.seconds(130 * SECOND, &draining), None);
    }

    #[test]
    fn readings_older_than_two_minutes_are_dropped_and_few_are_kept() {
        let mut estimate = Estimate::new();
        let now = discharging(20_000_000, Some(10_000_000));
        estimate.add(0, &now);
        estimate.add(200 * SECOND, &now);
        assert_eq!(estimate.readings.len(), 1);
        assert_eq!(estimate.seconds(200 * SECOND, &now), None);
        for millis in 0..200u64 {
            estimate.add(200 * SECOND + millis * 1_000_000, &now);
        }
        assert_eq!(estimate.readings.len(), READINGS_MOST);
        // The readings are old enough once no new one comes.
        assert_eq!(estimate.seconds(400 * SECOND, &now), None);
    }

    #[test]
    fn without_a_power_the_energy_change_gives_it() {
        let mut estimate = Estimate::new();
        // 1 Wh in 120 s is 30 W.
        estimate.add(0, &discharging(21_000_000, None));
        estimate.add(60 * SECOND, &discharging(20_500_000, None));
        let now = discharging(20_000_000, None);
        estimate.add(120 * SECOND, &now);
        assert_eq!(estimate.seconds(120 * SECOND, &now), Some(20_000_000 * 3600 / 30_000_000));
        // No change of energy is no power, and no time.
        let mut still = Estimate::new();
        still.add(0, &now);
        still.add(90 * SECOND, &now);
        assert_eq!(still.seconds(90 * SECOND, &now), None);
        // Neither power nor energy.
        let blind = Charge { energy_uwh: None, power_uw: None, ..now };
        let mut none = Estimate::new();
        none.add(0, &blind);
        none.add(90 * SECOND, &blind);
        assert_eq!(none.seconds(90 * SECOND, &blind), None);
    }

    #[test]
    fn full_and_not_charging_have_no_time() {
        for state in [State::Full, State::NotCharging] {
            let charge = Charge { state, ..discharging(50_000_000, Some(5)) };
            let mut estimate = Estimate::new();
            estimate.add(0, &charge);
            estimate.add(90 * SECOND, &charge);
            assert_eq!(estimate.seconds(90 * SECOND, &charge), None, "{state:?}");
        }
    }
}
