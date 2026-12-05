// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The boot manager's own time (design 3.6.9).
//!
//! `startup(8)` reads the boot loader's time from ACPI's FPDT, which counts
//! the time a person spent at the menu as the loader's. Just before an
//! image starts, the boot manager sets two volatile variables under
//! Dukovo's vendor GUID, each 8 bytes, little-endian, in microseconds:
//! `StartMenuWaitUSec`, the time from the start of the wait (the hidden
//! second, the menu and its countdown) to the start, and `StartLoaderUSec`,
//! the rest of the time since the boot manager began. The processor's
//! time-stamp counter is read at both ends, and its rate is measured once,
//! against the firmware's `Stall`, as the counter has no rate the firmware
//! tells. A variable the firmware refuses is left unset: the time is a
//! report, never a reason not to start. If `startup` shows no menu time,
//! the variables are the first thing to look at (`efibootmgr`-style tools
//! list them under the GUID of `efiapi::vars::DUKOVO`). The menu's
//! countdown is timed with the same counter and rate
//! (`boot_manager::clock`).

use efiapi::{Firmware, cpu, event, vars};

/// How long the counter's rate is measured for, in microseconds.
const CALIBRATION_US: usize = 5000;

/// The two times, as the cycles of the counter.
pub struct Times {
    began: u64,
    waiting_since: Option<u64>,
    /// The counter's rate, once measured: `Some(None)` when it could not be.
    hertz: Option<Option<u64>>,
}

impl Times {
    /// Times from the counter value `began`, read first thing.
    pub fn new(began: u64) -> Times {
        Times { began, waiting_since: None, hertz: None }
    }

    /// The counter's rate in cycles a second, measured the first time it
    /// is asked for.
    pub fn hertz(&mut self, firmware: &Firmware) -> Option<u64> {
        *self.hertz.get_or_insert_with(|| counter_hertz(firmware))
    }

    /// The wait for a person or a countdown begins, if it has not already.
    pub fn wait_begins(&mut self) {
        self.waiting_since.get_or_insert_with(cpu::rdtsc);
    }

    /// Sets the two variables as an image is about to start.
    pub fn publish(&mut self, firmware: &Firmware) {
        let now = cpu::rdtsc();
        let waited = self.waiting_since.map_or(0, |since| now.saturating_sub(since));
        let own = now.saturating_sub(self.began).saturating_sub(waited);
        let Some(hertz) = self.hertz(firmware) else { return };
        for (name, cycles) in [("StartMenuWaitUSec", waited), ("StartLoaderUSec", own)] {
            let microseconds = microseconds(cycles, hertz);
            // The system reads them after the start, so runtime access is
            // set; no non-volatile bit, so they do not outlive the boot.
            let _ = vars::set_variable(
                firmware,
                name,
                &vars::DUKOVO,
                vars::BOOT_SERVICE_ACCESS | vars::RUNTIME_ACCESS,
                &microseconds.to_le_bytes(),
            );
        }
    }
}

/// The counter's rate in cycles a second, measured against `Stall`.
pub(crate) fn counter_hertz(firmware: &Firmware) -> Option<u64> {
    let before = cpu::rdtsc();
    event::stall(firmware, CALIBRATION_US).ok()?;
    let cycles = cpu::rdtsc().saturating_sub(before);
    let hertz = u128::from(cycles) * 1_000_000 / CALIBRATION_US as u128;
    u64::try_from(hertz).ok().filter(|&hertz| hertz > 0)
}

fn microseconds(cycles: u64, hertz: u64) -> u64 {
    u64::try_from(u128::from(cycles) * 1_000_000 / u128::from(hertz)).unwrap_or(u64::MAX)
}
