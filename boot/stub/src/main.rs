// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The startup image's program (ADR 0960): it reads the kernel and its
//! modules from beside the image, checks them against the hashes the
//! image names and starts the kernel as Multiboot2 does.
//!
//! The boot manager starts the image with `LoadImage` and `StartImage` and
//! a request in its load options; started with none, from the firmware's own
//! menu or a shell, the stub starts the kernel with the image's own flags.
//! [`own`] reads the image and the request, [`load`] the files, [`measure`]
//! records them in the TPM (ADR 0973), [`prepare`]
//! takes everything the hand-off needs while boot services still run, and
//! [`launch`] ends them and starts the kernel. Every failure before that
//! frees what the stub took and returns to the starter with the reason,
//! which names the file and says "missing" or "damaged", or names the
//! memory the firmware keeps. The boot tests `boot-manager-fallback` and
//! `boot-manager-memory` cover those paths; a start that stops with no
//! message is read in the serial log, where the stub writes its own lines.

#![no_std]
#![no_main]
#![forbid(unsafe_code)]

extern crate alloc;

mod launch;
mod load;
mod map;
mod measure;
mod message;
mod own;
mod prepare;

use efiapi::{Firmware, Status};
use startup_image::cmdline;

#[global_allocator]
static ALLOCATOR: efiapi::Allocator = efiapi::Allocator;

#[panic_handler]
fn panic(info: &core::panic::PanicInfo<'_>) -> ! {
    efiapi::panic(info)
}

efiapi::entry!(main);

/// Steps 1 to 7 of the design, then the end of boot services. Returns only
/// when the start failed, with the status and reason for the starter.
fn main(firmware: Firmware) -> Status {
    let starter = own::starter(&firmware);
    match stage(&firmware) {
        Ok(prepared) => launch::launch(firmware, prepared, starter),
        Err(failure) => failure.leave(&firmware, starter),
    }
}

/// Everything before boot services end. What this takes is freed when it
/// fails, by the drop of the pages.
fn stage(firmware: &Firmware) -> Result<prepare::Prepared, message::Failure> {
    let own = own::read(firmware)?;
    let loaded = load::load(firmware, &own)?;
    let version = own.about.version.as_deref();
    let command_line = cmdline::kernel_line(&own.request, &own.flags, version);
    let log = measure::measure(firmware, &own, &loaded, &command_line);
    prepare::prepare(firmware, &own, loaded, command_line, log)
}
