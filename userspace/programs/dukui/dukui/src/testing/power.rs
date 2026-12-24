// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The machine's power, its sleep and its want of memory in a test
//! (section 18.6 of the design).

use std::time::Duration;

use dukui_platform::Event;

use super::TestApp;
use crate::{Power, PowerSource, Thermal, TrimLevel};

/// The machine's power, for a test to set with [`TestApp::set_power`].
///
/// ```
/// use dukui::testing::TestPower;
///
/// let low = TestPower::battery(0.2).saving(true);
/// # let _ = low;
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TestPower(Power);

impl TestPower {
    /// The mains, on a machine with no battery.
    #[must_use]
    pub fn mains() -> TestPower {
        TestPower::default()
    }

    /// A battery with `charge` left, from 0 to 1, which an app reads
    /// rounded down to a step of 0.05.
    #[must_use]
    pub fn battery(charge: f64) -> TestPower {
        TestPower(Power::default().powered(true, false).charged(Some(Power::steps(charge))))
    }

    /// It, saving power or not.
    #[must_use]
    pub fn saving(self, saving: bool) -> TestPower {
        let on_battery = self.0.source() == PowerSource::Battery;
        TestPower(self.0.powered(on_battery, saving))
    }

    /// It, on a machine that runs as hot as `thermal`.
    #[must_use]
    pub fn thermal(self, thermal: Thermal) -> TestPower {
        TestPower(self.0.heated(thermal))
    }
}

impl TestApp {
    /// Sets the machine's power, which the app hears of at once: until
    /// then the machine runs on the mains and has no battery.
    pub fn set_power(&mut self, power: TestPower) {
        self.start();
        self.engine_mut().host.power_is(power.0);
        self.settle_work();
    }

    /// Has the machine sleep for `asleep`: the app hears that it is about
    /// to, does nothing until it wakes, and then fires each timer that came
    /// due once.
    ///
    /// # Panics
    ///
    /// When it would wake after the last instant the clock holds.
    pub fn sleep(&mut self, asleep: Duration) {
        self.start();
        self.engine_mut().host.platform_mut().push(Event::Sleep);
        self.settle_work();
        let woke = self.clock.get().checked_add(asleep);
        self.clock.set(woke.expect("the machine wakes within the instants the clock holds"));
        self.engine_mut().host.platform_mut().push(Event::Wake);
        self.settle_work();
    }

    /// Has the app hear that a screen was plugged in or pulled out.
    pub fn change_screens(&mut self) {
        self.start();
        self.engine_mut().host.platform_mut().push(Event::ScreensChanged);
        self.settle_work();
    }

    /// Has the system ask for memory back, as `level` says: DukUI's caches
    /// go, then each model's and component's `trim` runs.
    pub fn trim(&mut self, level: TrimLevel) {
        self.start();
        self.engine_mut().host.trim(level);
        self.settle_work();
    }
}
