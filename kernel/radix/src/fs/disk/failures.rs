// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Why a driver that knows a PCI function could not set it up, which
//! `/kernel/bus/pci/devices/<address>/bind_error` says (radix-sysfs(5)). A
//! function a driver took has [`super::set_driver`]'s name in place of one.

use alloc::vec::Vec;
use core::fmt::{Display, Write as _};

use radix_hw::pci::Address;
use radix_klog::TextBuf;
use radix_mm::{Flags, HEAP, Kmalloc};
use radix_sync::Mutex;

/// A driver that failed on a function, and why, cut where it is longer.
#[derive(Clone, Debug)]
pub struct Failure {
    address: Address,
    /// The driver's name, its crate's.
    pub driver: &'static str,
    /// What it said.
    pub why: TextBuf<96>,
}

static FAILURES: Mutex<Vec<Failure, Kmalloc>> =
    Mutex::new(Vec::new_in(HEAP.with(Flags::MAY_SLEEP)));

/// Records that `driver` could not set up the function at `address`.
/// Without memory for it the function shows no driver and no reason. Kept
/// out of the frame of the PCI scan.
#[inline(never)]
pub fn set_failure(address: Address, driver: &'static str, why: &dyn Display) {
    let mut said = TextBuf::new();
    // What does not fit is left out.
    let _ = write!(said, "{why}");
    let mut failures = FAILURES.lock();
    if failures.try_reserve(1).is_ok() {
        let _ = failures.push_within_capacity(Failure { address, driver, why: said });
    }
}

/// Forgets why no driver has the function at `address`, whose card was
/// taken out: the next one there is another.
pub(super) fn forget(address: Address) {
    FAILURES.lock().retain(|failure| failure.address != address);
}

/// Which driver failed on the function at `address`, and why.
pub fn failure(address: Address) -> Option<Failure> {
    FAILURES.lock().iter().find(|failure| failure.address == address).cloned()
}
