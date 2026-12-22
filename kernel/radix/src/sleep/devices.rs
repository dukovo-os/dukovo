// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What the devices do while the machine sleeps (ADR 1180). They keep
//! their power, and what uses some, or keeps interrupting, is quieted:
//!
//! - the backlight goes off, or as low as the firmware lets it;
//! - the sound outputs stop, and what was queued on them is dropped;
//! - the network cards are not looked at: frames fill a card's receive
//!   ring, and then it is silent. Connections live as long as their other
//!   ends let them;
//! - the disks' write caches are emptied, and platters stop;
//! - the touchpads sleep, or stop reporting: a lid pressed on one would
//!   otherwise be heard all night. Keyboards and mice go on, as their keys
//!   and buttons wake the machine;
//! - the hardware watchdog stops, as Spark, which pets it, is frozen;
//! - the firmware is told last ([`crate::acpi::sleep`]), and may then let
//!   the whole chipset rest once every CPU does.
//!
//! The programs are frozen before and thawed after, so no request of
//! theirs comes meanwhile. The kernel's own threads run on, and those that
//! drive the sound outputs and the cards wait in [`stay`].

use core::sync::atomic::{AtomicBool, Ordering};

use crate::sched::wait;
use crate::{acpi, audio, backlight, i2c, input, watchdog};

/// Whether the devices rest.
static RESTING: AtomicBool = AtomicBool::new(false);

fn key() -> usize {
    &raw const RESTING as usize
}

/// Whether the devices rest.
pub fn resting() -> bool {
    RESTING.load(Ordering::Acquire)
}

/// Waits, in a driver's thread, for as long as the devices rest.
pub fn stay(reason: &'static str) {
    wait::wait_until(key(), reason, || !resting());
}

/// The devices at rest, until [`Rested::wake`].
#[must_use]
pub struct Rested {
    /// Whether the watchdog ran.
    watched: bool,
}

/// Has the devices rest.
pub fn rest() -> Rested {
    let watched = watchdog::pause();
    RESTING.store(true, Ordering::Release);
    audio::kick_all();
    backlight::rest(true);
    input::rest_touchpad(true);
    i2c::hid::rest(true);
    crate::fs::disk::rest();
    acpi::sleep::rest();
    Rested { watched }
}

impl Rested {
    /// Wakes them again, in the reverse order.
    pub fn wake(self) {
        acpi::sleep::wake();
        i2c::hid::rest(false);
        input::rest_touchpad(false);
        backlight::rest(false);
        RESTING.store(false, Ordering::Release);
        wait::wake_all(key());
        if self.watched {
            watchdog::resume();
        }
    }
}
