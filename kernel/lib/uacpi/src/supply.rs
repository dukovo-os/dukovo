// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What counts as a change of a power supply, and when the batteries are
//! read again (ADR 1136): the decisions behind `/kernel/supply_changes`.
//!
//! The kernel counts when an adapter goes online or offline, when a
//! battery's status or whole percent changes, and when a battery comes or
//! goes. It finds each by reading, so [`Supplies`] is told what every
//! read said (`kernel/radix/src/acpi/devices.rs` does the reading, with no
//! lock held, as AML may take milliseconds) and answers whether the read
//! is a change to count. A first read is never one: the count is of what
//! happened after the kernel knew.
//!
//! A battery is read again when the firmware notifies it, when the
//! firmware notifies an adapter (much firmware says nothing else when the
//! charger is pulled), and on a timer only while a battery charges or
//! discharges: every [`SLOW_NS`], every [`FAST_NS`] below [`LOW_PERCENT`].
//! A battery that is full or not charging has no timer, since nothing
//! moves its charge but a change of the mains, which the adapter's notify
//! says. [`Supplies::next_read_ns`] says when the next read is due, or
//! that none is.

use crate::power::{Info, State, Status};

/// The most batteries kept.
pub const BATTERIES: usize = 4;
/// The most adapters kept.
pub const ADAPTERS: usize = 2;

/// How long a charging or discharging battery goes without being read.
pub const SLOW_NS: u64 = 60_000_000_000;
/// The same, below [`LOW_PERCENT`], where a person has little time.
pub const FAST_NS: u64 = 20_000_000_000;
/// The charge, in percent, under which a battery is read every
/// [`FAST_NS`].
pub const LOW_PERCENT: u32 = 10;

/// What the change count compares of one battery.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Whether it is in its bay.
    pub present: bool,
    /// What it does, if it says.
    pub status: Option<Status>,
    /// Its charge in whole percent, if it says.
    pub percent: Option<u32>,
}

impl Look {
    /// What a read of a battery said: whether it is `present`, its
    /// description and its state.
    pub fn of(present: bool, info: Option<&Info>, state: Option<&State>) -> Look {
        match (present, info, state) {
            (true, Some(info), Some(state)) => {
                Look { present, status: Some(state.kind(info)), percent: state.percent(info) }
            }
            _ => Look { present, status: None, percent: None },
        }
    }

    /// Whether its charge is moving, so that it is read on a timer.
    fn moving(&self) -> bool {
        matches!(self.status, Some(Status::Charging | Status::Discharging))
    }

    fn period_ns(&self) -> u64 {
        if self.percent.is_some_and(|percent| percent < LOW_PERCENT) { FAST_NS } else { SLOW_NS }
    }
}

/// One battery's last read.
#[derive(Clone, Copy, Debug)]
struct Seen {
    look: Look,
    read_ns: u64,
}

/// What the kernel last read of its batteries and adapters.
#[derive(Debug)]
pub struct Supplies {
    batteries: [Option<Seen>; BATTERIES],
    adapters: [Option<bool>; ADAPTERS],
}

impl Supplies {
    /// Nothing read yet.
    pub const fn new() -> Self {
        Supplies { batteries: [None; BATTERIES], adapters: [None; ADAPTERS] }
    }

    /// Adapter `index` said `online` (`_PSR`), or nothing. Returns whether
    /// that is a change to count: it went online or offline.
    pub fn adapter_read(&mut self, index: usize, online: Option<bool>) -> bool {
        let Some(slot) = self.adapters.get_mut(index) else { return false };
        let before = core::mem::replace(slot, online);
        matches!((before, online), (Some(before), Some(now)) if before != now)
    }

    /// Battery `index` was read at `now_ns` and said `look`. Returns
    /// whether that is a change to count: its status or whole percent
    /// moved, or it came or went.
    pub fn battery_read(&mut self, index: usize, look: Look, now_ns: u64) -> bool {
        let Some(slot) = self.batteries.get_mut(index) else { return false };
        let before = slot.replace(Seen { look, read_ns: now_ns });
        before.is_some_and(|before| before.look != look)
    }

    /// Whether the machine runs on a battery that is low: no adapter is
    /// online, a battery discharges, and none of those that say how full
    /// they are has more than `percent` left.
    pub fn low(&self, percent: u32) -> bool {
        let looks = || self.batteries.iter().flatten().map(|seen| seen.look);
        !self.adapters.contains(&Some(true))
            && looks().any(|look| look.status == Some(Status::Discharging))
            && looks().any(|look| look.percent.is_some())
            && looks().filter_map(|look| look.percent).all(|left| left <= percent)
    }

    /// When the next battery is due to be read: the soonest of the
    /// batteries that charge or discharge. `None` when none does, and no
    /// timer runs; an adapter's notify, which reads the batteries again,
    /// is what arms it.
    pub fn next_read_ns(&self) -> Option<u64> {
        self.batteries
            .iter()
            .flatten()
            .filter(|seen| seen.look.moving())
            .map(|seen| seen.read_ns.saturating_add(seen.look.period_ns()))
            .min()
    }
}

impl Default for Supplies {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000_000_000;

    fn look(status: Status, percent: u32) -> Look {
        Look { present: true, status: Some(status), percent: Some(percent) }
    }

    fn charging(percent: u32) -> Look {
        look(Status::Charging, percent)
    }

    fn discharging(percent: u32) -> Look {
        look(Status::Discharging, percent)
    }

    #[test]
    fn an_adapter_going_online_or_offline_is_a_change() {
        let mut supplies = Supplies::new();
        assert!(!supplies.adapter_read(0, Some(false)), "the first read is not a change");
        assert!(!supplies.adapter_read(0, Some(false)));
        assert!(supplies.adapter_read(0, Some(true)));
        assert!(!supplies.adapter_read(0, Some(true)));
        assert!(supplies.adapter_read(0, Some(false)));
    }

    #[test]
    fn an_adapter_that_says_nothing_is_no_change() {
        let mut supplies = Supplies::new();
        assert!(!supplies.adapter_read(0, None));
        assert!(!supplies.adapter_read(0, Some(true)), "what was unknown is not a change");
        assert!(!supplies.adapter_read(0, None));
        assert!(!supplies.adapter_read(0, Some(false)));
        assert!(!supplies.adapter_read(ADAPTERS, Some(true)), "no room for it");
    }

    #[test]
    fn a_battery_counts_when_its_whole_percent_changes() {
        let mut supplies = Supplies::new();
        assert!(!supplies.battery_read(0, discharging(72), 0));
        assert!(!supplies.battery_read(0, discharging(72), SECOND), "the same percent");
        assert!(supplies.battery_read(0, discharging(71), 2 * SECOND));
        assert!(supplies.battery_read(0, discharging(72), 3 * SECOND), "up counts too");
    }

    #[test]
    fn a_battery_counts_when_its_status_changes() {
        let mut supplies = Supplies::new();
        assert!(!supplies.battery_read(0, discharging(50), 0));
        assert!(supplies.battery_read(0, charging(50), SECOND));
        assert!(supplies.battery_read(0, look(Status::Full, 50), 2 * SECOND));
        assert!(supplies.battery_read(0, look(Status::NotCharging, 50), 3 * SECOND));
        assert!(!supplies.battery_read(0, look(Status::NotCharging, 50), 4 * SECOND));
    }

    #[test]
    fn a_battery_that_comes_or_goes_counts() {
        let mut supplies = Supplies::new();
        let empty = Look::of(false, None, None);
        assert!(!supplies.battery_read(1, empty, 0));
        assert!(supplies.battery_read(1, discharging(40), SECOND), "it came");
        assert!(supplies.battery_read(1, empty, 2 * SECOND), "it went");
        assert!(!supplies.battery_read(1, empty, 3 * SECOND));
        assert!(!supplies.battery_read(BATTERIES, discharging(40), 0), "no room for it");
    }

    #[test]
    fn a_look_has_no_status_without_a_description_and_a_state() {
        let info = Info { full_capacity: Some(50_000), ..Info::default() };
        let state = State { charging: true, remaining: Some(25_000), ..State::default() };
        assert_eq!(Look::of(true, Some(&info), Some(&state)), charging(50));
        let unread = Look { present: true, status: None, percent: None };
        assert_eq!(Look::of(true, Some(&info), None), unread);
        assert_eq!(Look::of(true, None, Some(&state)), unread);
        assert_eq!(Look::of(false, Some(&info), Some(&state)), Look::default());
    }

    #[test]
    fn the_timer_runs_only_while_a_battery_charges_or_discharges() {
        let mut supplies = Supplies::new();
        assert_eq!(supplies.next_read_ns(), None, "nothing read");
        supplies.battery_read(0, look(Status::Full, 100), 0);
        assert_eq!(supplies.next_read_ns(), None, "full");
        supplies.battery_read(0, look(Status::NotCharging, 80), 10 * SECOND);
        assert_eq!(supplies.next_read_ns(), None, "not charging");
        supplies.battery_read(0, Look::of(false, None, None), 20 * SECOND);
        assert_eq!(supplies.next_read_ns(), None, "no battery");
        supplies.battery_read(0, discharging(80), 30 * SECOND);
        assert_eq!(supplies.next_read_ns(), Some(90 * SECOND));
        supplies.battery_read(0, charging(81), 100 * SECOND);
        assert_eq!(supplies.next_read_ns(), Some(160 * SECOND));
        supplies.battery_read(0, look(Status::Full, 100), 160 * SECOND);
        assert_eq!(supplies.next_read_ns(), None, "full again");
    }

    #[test]
    fn the_battery_is_low_once_every_one_that_says_is() {
        let mut supplies = Supplies::new();
        assert!(!supplies.low(5), "a machine with no battery");
        supplies.battery_read(0, discharging(5), 0);
        assert!(supplies.low(5));
        assert!(!supplies.low(4));
        // The charger may be plugged in though the battery discharges yet.
        supplies.adapter_read(0, Some(true));
        assert!(!supplies.low(5));
        supplies.adapter_read(0, Some(false));
        assert!(supplies.low(5));
        // A second battery that has more left, used after the first.
        supplies.battery_read(1, look(Status::NotCharging, 80), 0);
        assert!(!supplies.low(5));
        supplies.battery_read(1, Look::default(), 0);
        assert!(supplies.low(5));
        supplies.battery_read(0, charging(5), 0);
        assert!(!supplies.low(5));
    }

    #[test]
    fn a_battery_that_does_not_say_how_full_it_is_is_not_low() {
        let mut supplies = Supplies::new();
        let silent = Look { present: true, status: Some(Status::Discharging), percent: None };
        supplies.battery_read(0, silent, 0);
        assert!(!supplies.low(100));
    }

    #[test]
    fn a_low_battery_is_read_every_twenty_seconds() {
        let mut supplies = Supplies::new();
        supplies.battery_read(0, discharging(10), 0);
        assert_eq!(supplies.next_read_ns(), Some(SLOW_NS), "10 percent is not below 10");
        supplies.battery_read(0, discharging(9), 5 * SECOND);
        assert_eq!(supplies.next_read_ns(), Some(5 * SECOND + FAST_NS));
        supplies.battery_read(0, charging(9), 6 * SECOND);
        assert_eq!(supplies.next_read_ns(), Some(6 * SECOND + FAST_NS), "charging too");
    }

    #[test]
    fn the_soonest_of_several_batteries_is_due_first() {
        let mut supplies = Supplies::new();
        supplies.battery_read(0, discharging(60), 0);
        supplies.battery_read(1, discharging(5), 30 * SECOND);
        assert_eq!(supplies.next_read_ns(), Some(50 * SECOND));
        supplies.battery_read(1, look(Status::Full, 100), 40 * SECOND);
        assert_eq!(supplies.next_read_ns(), Some(SLOW_NS), "the other one's");
    }

    /// The mains is pulled on a full battery, which has no timer; firmware
    /// that notifies only the adapter has the kernel read the adapter and
    /// every battery, and the discharging battery arms the timer.
    #[test]
    fn an_adapters_notify_reads_the_batteries_and_arms_the_timer() {
        let mut supplies = Supplies::new();
        supplies.adapter_read(0, Some(true));
        supplies.battery_read(0, look(Status::Full, 100), 0);
        assert_eq!(supplies.next_read_ns(), None);
        let now = 500 * SECOND;
        let counted = [
            supplies.adapter_read(0, Some(false)),
            supplies.battery_read(0, discharging(100), now),
        ];
        assert_eq!(counted, [true, true]);
        assert_eq!(supplies.next_read_ns(), Some(now + SLOW_NS));
        // The charger comes back and the battery, nearly full, charges.
        let now = now + 5 * SECOND;
        assert!(supplies.adapter_read(0, Some(true)));
        assert!(supplies.battery_read(0, charging(99), now));
        assert_eq!(supplies.next_read_ns(), Some(now + SLOW_NS));
    }
}
