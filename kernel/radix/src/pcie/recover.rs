// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! Devices that run again after a fatal error, or after their link was
//! down (ADR 0672).
//!
//! A device whose link went down, or was reset, has lost its settings:
//! [`revive`] writes back those the kernel keeps
//! ([`radix_hw::pci::card::Saved`]) and has its driver set it up again.
//! After a fatal error that no port contained, [`after_fatal`] resets the
//! link first. Both only do so when every driver behind the port can set
//! its device up again, which is an NVMe controller's; the others' devices
//! stay marked failed.

use core::sync::atomic::Ordering;

use radix_hw::pci::Function;
use radix_klog::{error, warn};

use super::port::{self, Port, wait};
use super::{Entry, EntryRef, aer, entries, link};
use crate::fs::disk;

/// How long a device has to answer after its reset, in nanoseconds: the
/// second the specification gives it (PCIe 6.0, 6.6.1), and four more for
/// disks that take longer.
pub(super) const ANSWER_NS: u64 = 5_000_000_000;

/// Marks every function below `port` failed; returns how many.
pub(super) fn mark_below(port: &Entry) -> usize {
    let below = entries(|entry| entry.is_below(port));
    for entry in &below {
        entry.failed.store(true, Ordering::Relaxed);
    }
    below.len()
}

/// After a fatal error that the function `entry` just reported, which marked
/// it failed: resets the link it is behind, or that it is the port of, and
/// has the drivers of all that is behind the port set them up again, if they
/// all can. From the `pcie-aer` thread.
pub(super) fn after_fatal(entry: &EntryRef) {
    let failed = || entry.failed.load(Ordering::Relaxed);
    if !failed() {
        return;
    }
    let Some(port) = port::at(entry.address()).or_else(|| port::above(entry.address())) else {
        return;
    };
    let _card = port.card.lock();
    let below = entries(|other| other.is_below(&port.entry));
    // One that is contained is the containment's to bring back.
    if below.is_empty() || port.is_containing() || !failed() {
        return;
    }
    if let Some(stuck) = below.iter().find(|other| !disk::revives(other.address())) {
        if aer::may_say(port.entry.address()) {
            warn!(
                "PCIe: the link of {} is not reset: the driver of {} could not set it up again",
                port.entry.address(),
                stuck.address()
            );
        }
        return;
    }
    if port.reset_link() && revive(port) {
        entry.failed.store(false, Ordering::Relaxed);
        warn!(
            "PCIe: the link of {} was reset after the fatal error, and what is behind it runs again",
            port.entry.address()
        );
    } else {
        error!(
            "PCIe: the link of {} was reset after the fatal error, and what is behind it did not \
             come back",
            port.entry.address()
        );
    }
}

/// Has every device behind `port` set up again after its link was down, or
/// makes sure that it was not reset. Returns whether all of them run.
/// `port`'s `card` is to be held.
pub(super) fn revive(port: &Port) -> bool {
    let below = entries(|entry| entry.is_below(&port.entry));
    let intact = |entry: &EntryRef| {
        entry.saved.lock().as_ref().is_some_and(|saved| entry.function.keeps(saved))
    };
    if below.iter().all(intact) {
        return !below.is_empty();
    }
    for entry in &below {
        let function = &entry.function;
        let Some(saved) = *entry.saved.lock() else { return false };
        if !wait(|| !Function::answers(function.config()), ANSWER_NS) || !function.restore(&saved) {
            return false;
        }
        if entry.native() {
            aer::enable_reporting(entry);
        }
    }
    link::settle(&port.entry);
    for entry in &below {
        link::settle(entry);
    }
    let run = below.iter().all(|entry| disk::revive(&entry.function));
    if run {
        for entry in &below {
            entry.failed.store(false, Ordering::Relaxed);
        }
    }
    run
}
