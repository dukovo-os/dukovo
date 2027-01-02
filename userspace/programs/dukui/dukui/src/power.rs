// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's power, as an app reads it and DukUI follows it (section
//! 18.6 of the design).
//!
//! `system::power()` gives the [`Power`] a view, a subscription or a
//! command reads. DukUI spends less by itself too: [`Power::frame_rate`]
//! caps the animations that run by themselves, [`Power::background`] says
//! how `Background` tasks run, and timers use the whole of their tolerance
//! while [`Power::spares`].
//!
//! The window server says whether the machine runs on its battery and
//! whether it saves power, and the app's host reads the battery's charge
//! (`host/power.rs`).

use std::cell::Cell;

/// The steps the charge is told in: 20 to the whole, 5 percent each.
const STEPS: u8 = 20;

/// The percent in one step.
const STEP: u8 = 100 / STEPS;

/// How far a rising charge is past a step before it is told, in percent,
/// so that one that hovers at a step's edge tells nothing.
const PAST: u8 = 2;

/// The charge below which `Background` tasks are held on battery, in
/// steps: 20 percent.
const FLOOR: u8 = 20 / STEP;

/// The frames a second an animation that runs by itself shows at most on
/// battery, and while the machine saves power or runs hot.
const ON_BATTERY: u32 = 60;
const SAVING: u32 = 30;

/// What powers the machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum PowerSource {
    /// The mains, through an adapter or because it has no battery.
    #[default]
    Mains,
    /// Its battery.
    Battery,
}

/// How hot the machine runs, from the least to the most.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Thermal {
    /// As it should.
    #[default]
    Nominal,
    /// Warm, and its fans may be heard.
    Fair,
    /// So hot that the system slows the processor soon: an app makes less
    /// work, as with a smaller preview or a lower frame rate.
    Serious,
    /// So hot that the system slows the processor now: an app does only
    /// what the person waits for.
    Critical,
}

/// The machine's power, as [`system::power`](crate::system::power) gives
/// it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Power {
    source: PowerSource,
    /// The battery's charge in steps, if there is a battery.
    charge: Option<u8>,
    saving: bool,
    thermal: Thermal,
}

/// How the tasks at `Priority::Background` run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Background {
    /// As many at once as the pools take.
    #[default]
    Freely,
    /// One at a time.
    OneByOne,
    /// Those not started are held, each for a while at most.
    Held,
}

impl Power {
    /// What powers the machine.
    #[must_use]
    pub fn source(&self) -> PowerSource {
        self.source
    }

    /// The battery's charge from 0 to 1 in steps of 0.05, or `None` when
    /// the machine has no battery. An app hears of a new step up to two
    /// minutes after the battery reached it.
    #[must_use]
    pub fn charge(&self) -> Option<f64> {
        self.charge.map(|steps| f64::from(steps) / f64::from(STEPS))
    }

    /// Whether the machine is to use as little power as possible, as the
    /// person or a low battery has it.
    #[must_use]
    pub fn saving(&self) -> bool {
        self.saving
    }

    /// How hot the machine runs.
    #[must_use]
    pub fn thermal(&self) -> Thermal {
        self.thermal
    }

    /// Whether the machine runs on its battery or saves power, so that the
    /// app joins its wakes with other apps'.
    pub(crate) fn spares(self) -> bool {
        self.source == PowerSource::Battery || self.saving
    }

    /// The frames a second an animation that runs by itself shows at most;
    /// `None` for the display's own rate.
    pub(crate) fn frame_rate(self) -> Option<u32> {
        if self.saving || self.thermal >= Thermal::Serious {
            Some(SAVING)
        } else {
            (self.source == PowerSource::Battery).then_some(ON_BATTERY)
        }
    }

    /// How `Background` tasks run.
    pub(crate) fn background(self) -> Background {
        let low = self.charge.is_some_and(|steps| steps < FLOOR);
        match self.source {
            _ if self.saving || self.thermal == Thermal::Critical => Background::Held,
            PowerSource::Battery if low => Background::Held,
            PowerSource::Battery => Background::OneByOne,
            PowerSource::Mains => Background::Freely,
        }
    }

    /// It, with the source and the saving the window server says.
    pub(crate) fn powered(self, on_battery: bool, saving: bool) -> Power {
        let source = if on_battery { PowerSource::Battery } else { PowerSource::Mains };
        Power { source, saving, ..self }
    }

    /// It, with the battery at `charge` steps, or without one.
    pub(crate) fn charged(self, charge: Option<u8>) -> Power {
        Power { charge, ..self }
    }

    /// `charge`, from 0 to 1, in whole steps.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn steps(charge: f64) -> u8 {
        // 0.2 is a hair under a fifth.
        let whole = charge.clamp(0.0, 1.0) * f64::from(STEPS) + 1e-9;
        (0..=STEPS).rev().find(|steps| f64::from(*steps) <= whole).unwrap_or(0)
    }

    /// It, with the machine as hot as `thermal`.
    pub(crate) fn heated(self, thermal: Thermal) -> Power {
        Power { thermal, ..self }
    }
}

/// The step a battery of `percent` is told at, after `told`: the step it
/// is in, but for a rising charge the one before until it is 2 percent
/// past the edge.
pub(crate) fn step_of(percent: u8, told: Option<u8>) -> u8 {
    let percent = percent.min(100);
    let step = percent / STEP;
    let Some(told) = told.filter(|told| step > *told) else { return step };
    let past = percent == 100 || percent % STEP >= PAST;
    if past { step } else { (step - 1).max(told) }
}

thread_local! {
    /// The machine's power, for the views and commands of this thread: the
    /// UI thread.
    static POWER: Cell<Power> = const {
        Cell::new(Power {
            source: PowerSource::Mains,
            charge: None,
            saving: false,
            thermal: Thermal::Nominal,
        })
    };
}

/// The machine's power: what powers it, the battery's charge, whether it
/// saves power and how hot it runs. A view that reads it is built again
/// when it changes, and subscriptions that read it are read again.
#[must_use]
pub fn current() -> Power {
    POWER.get()
}

/// Records the machine's power, and says whether that is news.
pub(crate) fn hold(power: Power) -> bool {
    POWER.replace(power) != power
}

crate::recording::kept::own_variants!(PowerSource { Mains, Battery });
crate::recording::kept::own_variants!(Thermal { Nominal, Fair, Serious, Critical });
crate::recording::kept::own_record!(Power { source, charge, saving, thermal });

#[cfg(test)]
mod tests {
    use super::*;

    fn battery(charge: u8) -> Power {
        Power::default().powered(true, false).charged(Some(charge))
    }

    #[test]
    fn a_charge_is_told_in_steps_and_a_rising_one_a_little_past_each() {
        let mut told = None;
        for (percent, step) in [
            (52, 10),
            (50, 10),
            (49, 9),
            (50, 9),
            (51, 9),
            (52, 10),
            (61, 11),
            (62, 12),
            (59, 11),
            (99, 19),
            (100, 20),
            (4, 0),
            (0, 0),
            (255, 20),
        ] {
            let now = step_of(percent, told);
            assert_eq!(now, step, "at {percent} percent after {told:?}");
            told = Some(now);
        }
        assert_eq!(battery(9).charge(), Some(0.45));
        assert_eq!(Power::default().charge(), None);
    }

    #[test]
    fn what_runs_by_itself_shows_fewer_frames_on_battery_and_fewer_still_to_save() {
        assert_eq!(Power::default().frame_rate(), None);
        assert_eq!(battery(20).frame_rate(), Some(60));
        assert_eq!(Power::default().powered(false, true).frame_rate(), Some(30));
        assert_eq!(Power::default().heated(Thermal::Fair).frame_rate(), None);
        assert_eq!(battery(20).heated(Thermal::Serious).frame_rate(), Some(30));
    }

    #[test]
    fn background_work_goes_one_by_one_on_battery_and_waits_on_a_low_one() {
        assert_eq!(Power::default().background(), Background::Freely);
        assert_eq!(battery(4).background(), Background::OneByOne);
        assert_eq!(battery(3).background(), Background::Held);
        // A low battery that charges holds nothing.
        assert_eq!(battery(3).powered(false, false).background(), Background::Freely);
        assert_eq!(Power::default().powered(false, true).background(), Background::Held);
        assert_eq!(Power::default().heated(Thermal::Serious).background(), Background::Freely);
        assert_eq!(Power::default().heated(Thermal::Critical).background(), Background::Held);
    }
}
