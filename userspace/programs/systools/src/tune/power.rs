// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the machine's battery makes of the profile an administrator chose
//! (ADR 1185): the part of it that is for the battery, and `power-saver`
//! in its place while the battery is low.
//!
//! [`Now`] is what the kernel was last given, which the services of
//! tune(8) keep in [`STATE`], so that `tune` can show it, a later look can
//! tell whether anything changed, and sessiond(8) can tell the programs of
//! a session that the machine saves power. It is a file of a folder of its
//! own, as sessiond watches the folder and sees nothing else of theirs.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use supplies::Charge;

/// What the kernel was last given, as TOML.
pub const STATE: &str = "/system/live/tune/state/now.toml";

/// The profile in use while the battery is low.
pub const SAVER: &str = "power-saver";

/// The charge, in percent, at which a battery that runs down is low
/// unless an administrator says another.
pub const SAVER_BELOW: u8 = 20;

/// How far over that charge a low battery must get to be low no more: a
/// charge that goes up and down by a percent changes the profile once.
const MARGIN: u8 = 2;

/// What the kernel is given: the profile, and which part of it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Now {
    /// The profile an administrator chose, or the default.
    pub chosen: String,
    /// The profile in use: the one chosen, or [`SAVER`].
    pub in_use: String,
    /// Whether the machine runs on its battery.
    pub on_battery: bool,
    /// Whether that is low.
    pub low: bool,
    /// Whether the machine saves power at the cost of speed: [`SAVER`] is
    /// in use. sessiond(8) reads this.
    pub saving: bool,
}

impl Now {
    /// What the profile `chosen` comes to with the batteries at `charge`,
    /// low at `saver_below` percent, 0 for never. `before` is what the
    /// kernel was last given.
    pub fn of(chosen: &str, saver_below: u8, charge: Option<Charge>, before: Option<&Now>) -> Now {
        let on_battery = charge.is_some_and(|charge| !charge.on_mains);
        let margin = if before.is_some_and(|before| before.low) { MARGIN } else { 0 };
        let low = on_battery
            && saver_below > 0
            && charge.is_some_and(|charge| charge.percent <= saver_below.saturating_add(margin));
        let in_use = if low { SAVER } else { chosen };
        Now {
            chosen: chosen.to_string(),
            in_use: in_use.to_string(),
            on_battery,
            low,
            saving: in_use == SAVER,
        }
    }

    /// The words that say which part of which profile it is, for the log:
    /// `balanced on the battery`.
    pub fn words(&self) -> String {
        match (self.low, self.on_battery) {
            (true, _) => format!("{} for a low battery", self.in_use),
            (false, true) => format!("{} on the battery", self.in_use),
            (false, false) => self.in_use.clone(),
        }
    }

    /// What was kept in the file at `path`; none if nothing was, or it
    /// does not read.
    pub fn kept(path: &Path) -> Option<Now> {
        toml::from_str(&fs::read_to_string(path).ok()?).ok()
    }

    /// It as TOML.
    fn text(&self) -> String {
        let Now { chosen, in_use, on_battery, low, saving } = self;
        format!(
            "chosen = \"{chosen}\"\nin_use = \"{in_use}\"\non_battery = {on_battery}\n\
             low = {low}\nsaving = {saving}\n"
        )
    }

    /// Keeps it in the file at `path`, in one step.
    ///
    /// # Errors
    ///
    /// If the file or its folder cannot be written.
    pub fn keep(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let part = path.with_extension("part");
        fs::write(&part, self.text())?;
        fs::rename(&part, path)
    }
}

#[cfg(test)]
mod tests {
    use supplies::State;

    use super::*;

    fn charge(percent: u8, on_mains: bool) -> Option<Charge> {
        let state = if on_mains { State::Charging } else { State::Discharging };
        Some(Charge { percent, state, on_mains, energy_uwh: None, full_uwh: None, power_uw: None })
    }

    #[test]
    fn a_machine_with_no_battery_runs_the_profile_chosen() {
        let now = Now::of("throughput", 20, None, None);
        assert_eq!((now.in_use.as_str(), now.on_battery, now.low), ("throughput", false, false));
        assert!(!now.saving);
        assert_eq!(now.words(), "throughput");
    }

    #[test]
    fn a_low_battery_saves_power_whatever_was_chosen() {
        let at = |percent, on_mains| Now::of("balanced", 20, charge(percent, on_mains), None);
        assert_eq!(at(21, false).words(), "balanced on the battery");
        assert_eq!(at(20, false).words(), "power-saver for a low battery");
        assert!(at(20, false).saving && !at(21, false).saving);
        // Plugged in, it charges, however low it is.
        assert_eq!(at(3, true).words(), "balanced");
        // An administrator turned that off.
        assert_eq!(Now::of("balanced", 0, charge(3, false), None).in_use, "balanced");
        assert_eq!(Now::of("balanced", 0, charge(0, false), None).in_use, "balanced");
    }

    #[test]
    fn a_charge_that_goes_up_and_down_changes_the_profile_once() {
        let mut now = Now::of("balanced", 20, charge(20, false), None);
        for percent in [21, 20, 22, 19] {
            now = Now::of("balanced", 20, charge(percent, false), Some(&now));
            assert!(now.low, "{percent}");
        }
        now = Now::of("balanced", 20, charge(23, false), Some(&now));
        assert!(!now.low);
        now = Now::of("balanced", 20, charge(21, false), Some(&now));
        assert!(!now.low);
    }

    #[test]
    fn the_saver_chosen_saves_power_plugged_in_too() {
        let now = Now::of(SAVER, 20, charge(80, true), None);
        assert!(now.saving && !now.low && !now.on_battery);
    }

    #[test]
    fn what_was_kept_reads_back() {
        let folder = std::env::temp_dir().join(format!("tune-state-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let path = folder.join("state/now.toml");
        assert_eq!(Now::kept(&path), None);
        let now = Now::of("low-latency", 20, charge(9, false), None);
        now.keep(&path).unwrap();
        assert_eq!(Now::kept(&path), Some(now));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("in_use = \"power-saver\"\non_battery = true\n"), "{text}");
        fs::write(&path, "chosen = 3\n").unwrap();
        assert_eq!(Now::kept(&path), None);
        fs::remove_dir_all(&folder).unwrap();
    }
}
