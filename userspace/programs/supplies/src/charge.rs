// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's batteries taken together: how full they are, what they
//! are doing and whether the mains powers the machine.
//!
//! The files are Linux's (radix-sysfs(5)): `type`, `status`, `capacity`,
//! `energy_now`, `energy_full`, `power_now`, `online` and `present`. A
//! battery that counts in amperes has no energy files, so its percent
//! comes from `capacity` and no time is told.

use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::power::{flag, number, text};

/// What the machine's batteries are doing, as their `status` files say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum State {
    /// At least one battery takes charge.
    Charging,
    /// At least one battery gives charge and none takes it.
    Discharging,
    /// Every battery is full.
    Full,
    /// The mains is there and nothing charges: a full-enough battery
    /// held back, or a status the firmware does not say.
    NotCharging,
}

/// The machine's batteries taken together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charge {
    /// How full they are, 0 to 100.
    pub percent: u8,
    /// What they are doing.
    pub state: State,
    /// Whether an adapter powers the machine.
    pub on_mains: bool,
    /// What they hold now in µWh, the sum of `energy_now`, when every
    /// battery says it.
    pub energy_uwh: Option<u64>,
    /// What they hold when full in µWh, the sum of `energy_full`,
    /// likewise.
    pub full_uwh: Option<u64>,
    /// What they draw or take in µW, the sum of `power_now`, likewise.
    pub power_uw: Option<u64>,
}

/// What one present battery says.
struct Battery {
    status: Option<String>,
    capacity: Option<u64>,
    energy_now: Option<u64>,
    energy_full: Option<u64>,
    power_now: Option<u64>,
}

/// The batteries in `root`, a folder like `/kernel/class/power_supply`
/// with one folder for each supply, as one [`Charge`]. A supply counts
/// as a battery when its `type` is `Battery` and its `present` is not 0.
/// `None` when there is none, or none says how full it is.
#[must_use]
pub fn charge(root: &Path) -> Option<Charge> {
    let mut dirs: Vec<_> = fs::read_dir(root)
        .map_or_else(|_| Vec::new(), |entries| entries.flatten().map(|e| e.path()).collect());
    dirs.sort();
    let kind = |dir: &Path| text(dir, "type");
    let batteries: Vec<Battery> = dirs
        .iter()
        .filter(|dir| kind(dir).as_deref() == Some("Battery") && number(dir, "present") != Some(0))
        .map(|dir| Battery {
            status: text(dir, "status"),
            capacity: number(dir, "capacity"),
            energy_now: number(dir, "energy_now"),
            energy_full: number(dir, "energy_full"),
            power_now: number(dir, "power_now"),
        })
        .collect();
    if batteries.is_empty() {
        return None;
    }
    let energy_uwh = sum(&batteries, |b| b.energy_now);
    let full_uwh = sum(&batteries, |b| b.energy_full);
    let power_uw = sum(&batteries, |b| b.power_now);
    let percent = percent(&batteries, energy_uwh, full_uwh)?;
    let state = state(&batteries);
    let adapters: Vec<_> =
        dirs.iter().filter(|dir| matches!(kind(dir).as_deref(), Some("Mains" | "USB"))).collect();
    // A machine that shows no adapter is on the mains unless its battery
    // is running down.
    let on_mains = if adapters.is_empty() {
        state != State::Discharging
    } else {
        adapters.iter().any(|dir| flag(dir, "online") == Some(true))
    };
    Some(Charge { percent, state, on_mains, energy_uwh, full_uwh, power_uw })
}

/// What `value` gives for every battery, added up; `None` when one
/// does not say it.
fn sum(batteries: &[Battery], value: impl Fn(&Battery) -> Option<u64>) -> Option<u64> {
    batteries.iter().try_fold(0u64, |total, battery| total.checked_add(value(battery)?))
}

/// How full the batteries are: by their energy when every one says its
/// energy and its full energy, else by the mean of their `capacity`.
fn percent(batteries: &[Battery], energy: Option<u64>, full: Option<u64>) -> Option<u8> {
    let whole = |value: u128| u8::try_from(value.min(100)).ok();
    if let (Some(energy), Some(full)) = (energy, full)
        && full > 0
    {
        let (energy, full) = (u128::from(energy), u128::from(full));
        return whole((200 * energy + full) / (2 * full));
    }
    let said: Vec<u64> = batteries.iter().filter_map(|battery| battery.capacity).collect();
    let count = u128::try_from(said.len()).ok().filter(|count| *count > 0)?;
    let total: u128 = said.iter().map(|capacity| u128::from(*capacity)).sum();
    whole((2 * total + count) / (2 * count))
}

/// What the batteries do together: charging if any charges, else
/// discharging if any does, else full if all are.
fn state(batteries: &[Battery]) -> State {
    let says = |word: &str| batteries.iter().any(|b| b.status.as_deref() == Some(word));
    if says("Charging") {
        State::Charging
    } else if says("Discharging") {
        State::Discharging
    } else if batteries.iter().all(|b| b.status.as_deref() == Some("Full")) {
        State::Full
    } else {
        State::NotCharging
    }
}

impl Charge {
    /// Seconds until empty while discharging, until full while charging,
    /// from the power drawn now; `None` in the other states or without
    /// energy and power (power 0 too).
    #[must_use]
    pub fn seconds_now(&self) -> Option<u64> {
        seconds_at(self, self.power_uw?)
    }
}

/// Seconds until empty or full at `power_uw` µW, for the state `charge`
/// is in.
pub(crate) fn seconds_at(charge: &Charge, power_uw: u64) -> Option<u64> {
    let energy = charge.energy_uwh?;
    let to_go = match charge.state {
        State::Discharging => energy,
        State::Charging => charge.full_uwh?.saturating_sub(energy),
        State::Full | State::NotCharging => return None,
    };
    if power_uw == 0 {
        return None;
    }
    u64::try_from(u128::from(to_go) * 3600 / u128::from(power_uw)).ok()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A power_supply folder with `supplies`, each a name and its files.
    pub(crate) fn root(name: &str, supplies: &[(&str, &[(&str, &str)])]) -> PathBuf {
        let root =
            std::env::temp_dir().join(format!("supplies-charge-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        for (supply, files) in supplies {
            let dir = root.join(supply);
            fs::create_dir_all(&dir).unwrap();
            for (file, value) in *files {
                fs::write(dir.join(file), format!("{value}\n")).unwrap();
            }
        }
        root
    }

    const AC: (&str, &[(&str, &str)]) = ("AC", &[("type", "Mains"), ("online", "1")]);

    fn battery<'a>(
        status: &'a str,
        now: &'a str,
        full: &'a str,
        power: &'a str,
    ) -> Vec<(&'a str, &'a str)> {
        vec![
            ("type", "Battery"),
            ("status", status),
            ("energy_now", now),
            ("energy_full", full),
            ("power_now", power),
            ("capacity", "1"),
        ]
    }

    #[test]
    fn no_battery_is_none() {
        let dir = root("none", &[AC]);
        assert_eq!(charge(&dir), None);
        assert_eq!(charge(&dir.join("missing")), None);
        let absent = root("absent", &[("BAT0", &[("type", "Battery"), ("present", "0")])]);
        assert_eq!(charge(&absent), None);
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(absent);
    }

    #[test]
    fn one_battery_discharging_has_a_percent_and_a_time() {
        let bat = battery("Discharging", "36000000", "50000000", "10000000");
        let dir = root("one", &[("AC", &[("type", "Mains"), ("online", "0")]), ("BAT0", &bat)]);
        let got = charge(&dir).unwrap();
        assert_eq!(
            got,
            Charge {
                percent: 72,
                state: State::Discharging,
                on_mains: false,
                energy_uwh: Some(36_000_000),
                full_uwh: Some(50_000_000),
                power_uw: Some(10_000_000),
            }
        );
        // 36 Wh at 10 W: 3.6 hours.
        assert_eq!(got.seconds_now(), Some(12_960));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_percent_comes_from_the_energy_summed_and_rounded() {
        let one = battery("Discharging", "1", "3", "0");
        let two = battery("Discharging", "1", "3", "0");
        let dir = root("sum", &[("BAT0", &one), ("BAT1", &two)]);
        assert_eq!(charge(&dir).unwrap().percent, 33);
        let _ = fs::remove_dir_all(&dir);
        let half = battery("Charging", "5", "10", "0");
        let dir = root("half", &[("BAT0", &half)]);
        assert_eq!(charge(&dir).unwrap().percent, 50);
        let _ = fs::remove_dir_all(&dir);
        let up = battery("Charging", "199", "300", "0");
        let dir = root("up", &[("BAT0", &up)]);
        assert_eq!(charge(&dir).unwrap().percent, 66);
        let _ = fs::remove_dir_all(&dir);
        let over = battery("Full", "110", "100", "0");
        let dir = root("over", &[("BAT0", &over)]);
        assert_eq!(charge(&dir).unwrap().percent, 100);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn without_energy_the_percent_is_the_mean_of_the_capacities() {
        let a = [("type", "Battery"), ("status", "Discharging"), ("capacity", "80")];
        let b = [("type", "Battery"), ("status", "Discharging"), ("capacity", "41")];
        let dir = root("capacity", &[("BAT0", &a), ("BAT1", &b)]);
        let got = charge(&dir).unwrap();
        assert_eq!((got.percent, got.energy_uwh, got.power_uw), (61, None, None));
        assert_eq!(got.seconds_now(), None);
        let _ = fs::remove_dir_all(&dir);
        // One battery that does not say its energy turns the others' off.
        let with = battery("Discharging", "10", "100", "5");
        let without = [("type", "Battery"), ("status", "Discharging"), ("capacity", "30")];
        let dir = root("mixed", &[("BAT0", &with), ("BAT1", &without)]);
        let got = charge(&dir).unwrap();
        assert_eq!((got.percent, got.energy_uwh, got.full_uwh), (16, None, None));
        let _ = fs::remove_dir_all(&dir);
        // Zero full energy falls back to the capacity too.
        let zero =
            [("type", "Battery"), ("energy_now", "0"), ("energy_full", "0"), ("capacity", "7")];
        let dir = root("zero", &[("BAT0", &zero)]);
        assert_eq!(charge(&dir).unwrap().percent, 7);
        let _ = fs::remove_dir_all(&dir);
        // No percent at all is no battery to show.
        let bare = [("type", "Battery")];
        let dir = root("bare", &[("BAT0", &bare)]);
        assert_eq!(charge(&dir), None);
        let _ = fs::remove_dir_all(&dir);
        let big = [("type", "Battery"), ("capacity", "250")];
        let dir = root("big", &[("BAT0", &big)]);
        assert_eq!(charge(&dir).unwrap().percent, 100);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_state_is_charging_before_discharging_before_full() {
        let state_of = |name: &str, statuses: &[&str]| {
            let files: Vec<Vec<(&str, &str)>> = statuses
                .iter()
                .map(|status| vec![("type", "Battery"), ("status", *status), ("capacity", "50")])
                .collect();
            let names = ["BAT0", "BAT1"];
            let supplies: Vec<(&str, &[(&str, &str)])> =
                files.iter().enumerate().map(|(i, f)| (names[i], f.as_slice())).collect();
            let dir = root(name, &supplies);
            let state = charge(&dir).unwrap().state;
            let _ = fs::remove_dir_all(dir);
            state
        };
        assert_eq!(state_of("s1", &["Discharging", "Charging"]), State::Charging);
        assert_eq!(state_of("s2", &["Full", "Discharging"]), State::Discharging);
        assert_eq!(state_of("s3", &["Full", "Full"]), State::Full);
        assert_eq!(state_of("s4", &["Full", "Not charging"]), State::NotCharging);
        assert_eq!(state_of("s5", &["Unknown"]), State::NotCharging);
        assert_eq!(state_of("s6", &["Full"]), State::Full);
    }

    #[test]
    fn the_mains_is_any_adapter_online() {
        let bat = battery("Charging", "1", "2", "1");
        let off = ("AC", &[("type", "Mains"), ("online", "0")][..]);
        let usb = ("ucsi", &[("type", "USB"), ("online", "1")][..]);
        let on_mains = |name: &str, supplies: &[(&str, &[(&str, &str)])]| {
            let mut all = vec![("BAT0", bat.as_slice())];
            all.extend_from_slice(supplies);
            let dir = root(name, &all);
            let got = charge(&dir).unwrap().on_mains;
            let _ = fs::remove_dir_all(dir);
            got
        };
        assert!(on_mains("ac", &[AC]));
        assert!(!on_mains("off", &[off]));
        assert!(on_mains("usb", &[off, usb]));
        // No adapter folder: charging means the mains is there, and
        // discharging means it is not.
        assert!(on_mains("none", &[]));
        let draining = battery("Discharging", "1", "2", "1");
        let dir = root("draining", &[("BAT0", &draining)]);
        assert!(!charge(&dir).unwrap().on_mains);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn charging_counts_the_time_to_full_and_other_states_none() {
        let bat = battery("Charging", "20000000", "50000000", "15000000");
        let dir = root("to-full", &[AC, ("BAT0", &bat)]);
        let got = charge(&dir).unwrap();
        // 30 Wh to go at 15 W: two hours.
        assert_eq!(got.seconds_now(), Some(7200));
        let _ = fs::remove_dir_all(&dir);
        for (name, status, power) in [("full", "Full", "10"), ("held", "Not charging", "10")] {
            let bat = battery(status, "20", "50", power);
            let dir = root(name, &[AC, ("BAT0", &bat)]);
            assert_eq!(charge(&dir).unwrap().seconds_now(), None, "{status}");
            let _ = fs::remove_dir_all(&dir);
        }
        let idle = battery("Discharging", "20", "50", "0");
        let dir = root("idle", &[("BAT0", &idle)]);
        assert_eq!(charge(&dir).unwrap().seconds_now(), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
