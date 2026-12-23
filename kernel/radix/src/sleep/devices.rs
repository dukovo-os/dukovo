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
//! - the firmware is told last ([`crate::acpi::sleep`]), and may then let
//!   the whole chipset rest once every CPU does.
//!
//! The programs are frozen before and thawed after, so no request of
//! theirs comes meanwhile. The kernel's own threads run on, and those that
//! drive the sound outputs and the cards wait in [`stay`].

use core::sync::atomic::{AtomicBool, Ordering};

use crate::sched::wait;
use crate::{acpi, audio, backlight, i2c, input};

/// Whether the devices rest.
static RESTING: AtomicBool = AtomicBool::new(false);

fn key() -> usize {
    &raw const RESTING as usize
}

/// Whether the devices rest.
pub fn resting() -> bool {
    RESTING.load(Ordering::Acquire)
}

/// Waits, in a driver's thread, for as long as the devices rest. While they
/// do not, it costs one load: a network card's threads call it each time
/// they look for frames.
pub fn stay(reason: &'static str) {
    if resting() {
        wait::wait_until(key(), reason, || !resting());
    }
}

/// Has the devices rest, until [`wake`].
pub fn rest() {
    RESTING.store(true, Ordering::Release);
    audio::kick_all();
    backlight::rest(true);
    input::rest_touchpad(true);
    i2c::hid::rest(true);
    crate::fs::disk::rest();
    acpi::sleep::rest();
}

/// Wakes them again, in the reverse order.
pub fn wake() {
    acpi::sleep::wake();
    i2c::hid::rest(false);
    input::rest_touchpad(false);
    backlight::rest(false);
    RESTING.store(false, Ordering::Release);
    wait::wake_all(key());
}
