// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The end of boot services and the start of the kernel (steps 8 to 10 of
//! design 3.4).
//!
//! The map is read into its buffer just before `ExitBootServices`, with
//! nothing allocated or printed between the two. The firmware may refuse
//! the key once, when the map changed under it; the stub reads the map
//! again and tries a second time. A refusal after that means the firmware
//! is broken: the stub says so on the console and resets the machine, which
//! `ResetSystem` still does after boot services have ended or half ended.
//! Once they have ended the events the firmware measured since the event log
//! was copied are appended to it, the boot information is written from the
//! final map and the hand-off runs, with no way back.

use alloc::format;

use efiapi::memory::{Kept, free_pages, memory_map};
use efiapi::{ExitError, Firmware, Status, reset};
use startup_image::mb2::{self, EfiMap};

use crate::message::{firmware_call, say};
use crate::own::Starter;
use crate::prepare::Prepared;

/// Ends boot services and starts the kernel. Returns only when the memory
/// map cannot be read, after freeing what the stub took, with the status
/// the stub exits with.
pub fn launch(mut firmware: Firmware, prepared: Prepared, starter: Starter) -> Status {
    let Prepared { held, mut log, handoff, mut info, mut map, information, info_address, entry } =
        prepared;
    let mut modules = information.modules();
    let mut tries = 0;
    loop {
        let table = match memory_map(&firmware, map.bytes_mut()) {
            Ok(table) => table,
            Err(status) => {
                drop(handoff);
                let log = log.map(|log| log.pages);
                free_all(&firmware, held.into_iter().chain(log).chain([info, map]));
                let failure = firmware_call("cannot read the firmware's memory map")(status);
                return failure.leave(&firmware, starter);
            }
        };
        match firmware.exit_boot_services(&table) {
            Ok(runtime) => {
                let Ok(descriptor_size) = u32::try_from(table.descriptor_size()) else {
                    runtime.reset_cold();
                };
                // Ending boot services is measured too, and so is in the
                // firmware's final events table alone.
                if let (Some(log), Some(module)) = (&mut log, modules.last_mut()) {
                    let room = log.pages.bytes_mut();
                    let len = log.final_events.append(&runtime, room, log.len);
                    // The pages lie below 4 GiB, so the length fits.
                    module.end = module.start + len as u32;
                }
                let efi_map = EfiMap {
                    descriptor_size,
                    version: table.descriptor_version(),
                    bytes: table.bytes(),
                };
                let parts = information.parts(&modules, efi_map);
                // No console is left to say why, and a kernel with no
                // boot information cannot start.
                if mb2::write(info.bytes_mut(), &parts).is_err() {
                    runtime.reset_cold();
                }
                handoff.enter(runtime, info_address, entry);
            }
            Err(ExitError::StaleMapKey(back)) if tries == 0 => {
                tries += 1;
                firmware = back;
            }
            Err(ExitError::StaleMapKey(back)) => {
                broken(&back, "the memory map changed again as boot services were ending")
            }
            Err(ExitError::Refused(back, status)) => {
                broken(&back, &format!("boot services did not end: {status}"))
            }
        }
    }
}

/// Frees pages the stub kept.
fn free_all(firmware: &Firmware, pages: impl IntoIterator<Item = Kept>) {
    for pages in pages {
        // The start has failed already, and pages that cannot be freed
        // stay allocated until the next start.
        let _ = free_pages(firmware, pages);
    }
}

/// Says what the firmware did and restarts the machine: boot services are
/// half ended, so there is nothing to return to.
fn broken(firmware: &Firmware, reason: &str) -> ! {
    say(firmware, &format!("Dukovo's stub stops: {reason}. The computer restarts."));
    reset::cold(firmware)
}
