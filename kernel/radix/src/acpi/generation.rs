// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The VM Generation ID (ADR 1253): the number by which a virtual
//! machine's host tells it that it was taken up from a snapshot.
//!
//! [`find`] looks for the device whose `_CID` is `VM_Gen_Counter`, as
//! QEMU, Hyper-V and other hosts have it, asks its `ADDR` for the place of
//! the number, and has the random number generator watch it there
//! (`radix_random::watch`). The device also notifies when the number
//! changes; nothing listens, because the generator compares the number
//! itself each time before it makes numbers, and an interrupt would come
//! later than that.

use radix_hal::Aml;
use radix_klog::{info, warn};
use radix_uacpi::generation::{ID, address};

use crate::Arch;

/// Finds the device and has its number watched. Called once uACPI runs,
/// from a thread that may sleep. A machine has at most one; most have none.
pub fn find() {
    radix_uacpi::find_devices(ID, &mut |node| {
        if !node.present() {
            return;
        }
        let watched = node
            .package(c"ADDR", |package| address(package))
            .ok()
            .flatten()
            .ok_or("it gives no address")
            .and_then(Arch::watch_generation_id);
        match watched {
            Ok(()) => info!(
                "Random: seeded anew whenever this virtual machine is taken up from a snapshot"
            ),
            Err(why) => warn!(
                "Random: the VM Generation ID of {} is not watched: {why}; machines taken up \
                 from one snapshot may give the same random numbers",
                node.path()
            ),
        }
    });
}
