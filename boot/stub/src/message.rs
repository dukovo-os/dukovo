// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! What stops a start, and the lines the stub writes to the console.
//!
//! A [`Failure`] before boot services end goes back to whoever started the
//! stub as the image's exit status and reason, which the boot manager shows
//! (design 3.4), and to the console when a person started the stub by hand.
//! The console is the serial log under OVMF, so [`say`] is also where a
//! line that does not stop the start goes.

use alloc::format;
use alloc::string::String;

use efiapi::console::Console;
use efiapi::{Firmware, Status};

use crate::own::Starter;

/// Why a start stopped, in words a person can act on: the file and what is
/// wrong with it, or the memory and who holds it.
#[derive(Debug)]
pub struct Failure {
    pub status: Status,
    pub message: String,
}

impl Failure {
    /// A refusal the stub makes itself: something it read is not what a
    /// startup image promises. The firmware's own `EFI_LOAD_ERROR` says so.
    pub fn refused(message: String) -> Failure {
        Failure { status: Status::LOAD_ERROR, message }
    }

    /// Ends the stub with this reason. Started by hand, from the firmware's
    /// own menu or a shell, nobody reads the exit data, so the reason goes
    /// to the console too; the boot manager shows it itself. The caller has
    /// freed what the stub took, since [`efiapi::image::exit`] does not.
    pub fn leave(self, firmware: &Firmware, starter: Starter) -> Status {
        if starter == Starter::ByHand {
            say(firmware, &self.message);
        }
        efiapi::image::exit(firmware, self.status, &self.message)
    }
}

/// A firmware call that failed, as a failure that names what the stub was
/// doing.
pub fn firmware_call(doing: &'static str) -> impl Fn(Status) -> Failure {
    move |status| Failure { status, message: format!("{doing}: {status}") }
}

/// Writes a line to the console, which is the serial log under OVMF.
pub fn say(firmware: &Firmware, line: &str) {
    // A console that cannot be written to has no one to tell, and the
    // start goes on without it.
    let _ = Console::new(firmware).write(&format!("{line}\n"));
}
