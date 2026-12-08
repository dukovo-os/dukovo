// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! `ResetSystem` (UEFI 2.10, 8.5.1): restarting and shutting down.
//!
//! The boot manager resets after it sets `OsIndications` for the
//! firmware's settings; the panic handler resets after ten seconds; and
//! the stub resets through [`Runtime::reset_cold`](crate::Runtime) when
//! the firmware refuses to end boot services twice, since `ResetSystem` is
//! a runtime service and still works.

use core::ptr;

use r_efi::system::{RESET_COLD, RESET_SHUTDOWN, ResetType};

use crate::firmware::runtime_services;
use crate::{Firmware, Runtime, Status};

/// Restarts the machine, as at power-on.
pub fn cold(_: &Firmware) -> ! {
    reset(RESET_COLD)
}

/// Turns the machine off.
pub fn shutdown(_: &Firmware) -> ! {
    reset(RESET_SHUTDOWN)
}

impl Runtime {
    /// Restarts the machine, as at power-on, with boot services ended.
    pub fn reset_cold(&self) -> ! {
        reset(RESET_COLD)
    }
}

/// Asks the firmware to reset. It does not return; a firmware that does
/// has nothing to run the program on, so the processor waits.
pub(crate) fn reset(kind: ResetType) -> ! {
    if let Some(runtime) = runtime_services() {
        // SAFETY: ResetSystem takes a type, a status and no data.
        unsafe { (runtime.reset_system)(kind, Status::SUCCESS, 0, ptr::null_mut()) };
    }
    loop {
        core::hint::spin_loop();
    }
}
