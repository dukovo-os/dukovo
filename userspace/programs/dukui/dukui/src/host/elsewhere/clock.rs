// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The clock of a developer's computer that runs macOS or Windows, for an
//! app shown there (the file `host/clock.rs` is Dukovo's and Linux's).
//!
//! An app is shown with the clock and the zone its preview gives it, so
//! nothing here follows the computer's: the app's own timers wake it.

use std::path::Path;

use dukui_platform::Source;

use crate::DateTime;

/// The clock and the zone, of which nothing is watched.
#[derive(Default)]
pub(super) struct ClockWatch(());

/// What a wait heard of the clock: nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct ClockHeard {
    pub(super) set: bool,
    pub(super) zone: bool,
}

#[expect(clippy::unused_self, reason = "the other systems keep what they watch")]
impl ClockWatch {
    pub(super) fn new(_zone: &Path) -> ClockWatch {
        ClockWatch(())
    }

    pub(super) fn set_to(&mut self, _moment: DateTime) -> bool {
        false
    }

    pub(super) fn sources(&self) -> Vec<Source<'_>> {
        Vec::new()
    }

    pub(super) fn heard(&mut self) -> ClockHeard {
        ClockHeard::default()
    }
}
