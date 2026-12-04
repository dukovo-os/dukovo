// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The panic handler of the boot programs.
//!
//! A program declares `#[panic_handler] fn panic(info: &PanicInfo<'_>) ->
//! ! { efiapi::panic(info) }`. While boot services last, the message goes
//! to the console and stays there for ten seconds; then the machine is
//! reset, so that a machine nobody is at tries again (and the boot manager
//! counts the start as not seen through). After boot services have ended
//! there is no console to write to and the machine resets at once.

use core::fmt::{self, Write};
use core::panic::PanicInfo;

use crate::console;
use crate::firmware::active_boot_services;
use crate::reset;

/// How long the message stays, in microseconds.
const READING_TIME: usize = 10_000_000;

/// Writes through the console without asking for a token: the panic may
/// come from anywhere.
struct Message;

impl Write for Message {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        console::output(text).map_err(|_| fmt::Error)
    }
}

/// Shows the panic, waits and resets the machine.
pub fn panic(info: &PanicInfo<'_>) -> ! {
    if let Some(boot) = active_boot_services() {
        // The console may be what failed; the reset follows either way.
        let _ = writeln!(
            Message,
            "\nA boot program stopped: {info}\nThe computer restarts in 10 seconds."
        );
        // SAFETY: Stall takes a number of microseconds and nothing else.
        let _ = unsafe { (boot.stall)(READING_TIME) };
    }
    reset::reset(r_efi::system::RESET_COLD)
}
